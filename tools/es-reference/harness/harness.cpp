// EmulationStation differential-test harness.
//
// Exposes pure EmulationStation functions, compiled from ES's own sources,
// through a line protocol so MiSTerStation's tests can feed the same inputs
// to ES and to the Rust port (tests/es_reference*.rs, docs/es-reference.md).
//
// Protocol: one request per line on stdin, one response line on stdout.
// A request is TAB-separated fields: the command name, then its arguments.
// A response is "ok" followed by TAB-separated result fields, "ex" and the
// what() of a C++ exception thrown by ES, or "err" and a protocol error.
// Every field is escaped: "\\" for a backslash, "\t", "\n", "\r", and
// "\xHH" for any other byte outside 0x20..0x7E.
//
// The harness reads ES_HARNESS_HOME (the home path set with
// Utils::FileSystem::setHomePath before anything else) from the environment.

// Standard and third-party headers first: the access hack below must only
// apply to ES's own classes.
#include <algorithm>
#include <atomic>
#include <cerrno>
#include <chrono>
#include <climits>
#include <cmath>
#include <condition_variable>
#include <cstdarg>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <deque>
#include <exception>
#include <fstream>
#include <functional>
#include <future>
#include <iomanip>
#include <iostream>
#include <list>
#include <map>
#include <memory>
#include <mutex>
#include <random>
#include <set>
#include <sstream>
#include <stack>
#include <stdexcept>
#include <string>
#include <thread>
#include <type_traits>
#include <unordered_map>
#include <unordered_set>
#include <utility>
#include <vector>
#include <time.h>
#include <pugixml.hpp>
#include <SDL.h>
#include <ft2build.h>
#include FT_FREETYPE_H
#include <FreeImage.h>
#include <vlc/vlc.h>
#include <curl/curl.h>

// Test-only access to private state (Settings maps, ThemeData views,
// TextCache vertices...). ES's sources themselves are compiled unchanged.
#define private public
#define protected public
#include "utils/FileSystemUtil.h"
#include "utils/StringUtil.h"
#include "utils/TimeUtil.h"
#include "resources/Font.h"
#include "resources/TextureData.h"
#include "InputConfig.h"
#include "Log.h"
#include "MameNames.h"
#include "Settings.h"
#include "ThemeData.h"
#include "FileData.h"
#include "FileSorts.h"
#include "Gamelist.h"
#include "MetaData.h"
#include "PlatformId.h"
#include "SystemData.h"
#undef private
#undef protected

// Defined in InputConfig.cpp, not declared in its header.
std::string inputTypeToString(InputType type);
InputType stringToInputType(const std::string& type);

typedef std::vector<std::string> Fields;

// Escaping ------------------------------------------------------------------

static std::string escape(const std::string& in)
{
	static const char* hex = "0123456789ABCDEF";
	std::string out;
	out.reserve(in.size());
	for(unsigned char c : in)
	{
		if(c == '\\') out += "\\\\";
		else if(c == '\t') out += "\\t";
		else if(c == '\n') out += "\\n";
		else if(c == '\r') out += "\\r";
		else if(c < 0x20 || c > 0x7E)
		{
			out += "\\x";
			out += hex[c >> 4];
			out += hex[c & 15];
		}
		else out += (char)c;
	}
	return out;
}

static int hexValue(char c)
{
	if(c >= '0' && c <= '9') return c - '0';
	if(c >= 'a' && c <= 'f') return c - 'a' + 10;
	if(c >= 'A' && c <= 'F') return c - 'A' + 10;
	return -1;
}

static std::string unescape(const std::string& in)
{
	std::string out;
	out.reserve(in.size());
	for(size_t i = 0; i < in.size(); i++)
	{
		if(in[i] != '\\' || i + 1 >= in.size())
		{
			out += in[i];
			continue;
		}
		char c = in[++i];
		if(c == 't') out += '\t';
		else if(c == 'n') out += '\n';
		else if(c == 'r') out += '\r';
		else if(c == 'x' && i + 2 < in.size() && hexValue(in[i + 1]) >= 0 && hexValue(in[i + 2]) >= 0)
		{
			out += (char)(hexValue(in[i + 1]) * 16 + hexValue(in[i + 2]));
			i += 2;
		}
		else out += c;
	}
	return out;
}

static Fields split(const std::string& line)
{
	Fields fields;
	size_t start = 0;
	while(true)
	{
		size_t tab = line.find('\t', start);
		fields.push_back(unescape(line.substr(start, tab == std::string::npos ? std::string::npos : tab - start)));
		if(tab == std::string::npos)
			break;
		start = tab + 1;
	}
	return fields;
}

// Value formatting ------------------------------------------------------------

struct ProtocolError : std::runtime_error
{
	explicit ProtocolError(const std::string& what) : std::runtime_error(what) { }
};

static std::string fmtF(float v)
{
	char buf[64];
	snprintf(buf, sizeof(buf), "%.9g", v);
	return buf;
}

static std::string fmtD(double v)
{
	char buf[64];
	snprintf(buf, sizeof(buf), "%.17g", v);
	return buf;
}

static std::string fmtB(bool v) { return v ? "1" : "0"; }
static std::string fmtI(long long v) { return std::to_string(v); }
static std::string fmtU(unsigned long long v) { return std::to_string(v); }

static std::string fmtHex(unsigned int v)
{
	char buf[16];
	snprintf(buf, sizeof(buf), "%08X", v);
	return buf;
}

static std::string fmtV2(const Vector2f& v) { return fmtF(v.x()) + " " + fmtF(v.y()); }
static std::string fmtV4(const Vector4f& v)
{
	return fmtF(v.x()) + " " + fmtF(v.y()) + " " + fmtF(v.z()) + " " + fmtF(v.w());
}

static const std::string& arg(const Fields& f, size_t i)
{
	if(i >= f.size())
		throw ProtocolError("missing argument " + std::to_string(i) + " for " + f[0]);
	return f[i];
}

static long long argI(const Fields& f, size_t i)
{
	const std::string& s = arg(f, i);
	char* end = nullptr;
	errno = 0;
	long long v = strtoll(s.c_str(), &end, 10);
	if(s.empty() || *end || errno)
		throw ProtocolError("bad integer argument \"" + s + "\"");
	return v;
}

static float argF(const Fields& f, size_t i)
{
	const std::string& s = arg(f, i);
	char* end = nullptr;
	float v = strtof(s.c_str(), &end);
	if(s.empty() || *end)
		throw ProtocolError("bad float argument \"" + s + "\"");
	return v;
}

static bool argB(const Fields& f, size_t i) { return argI(f, i) != 0; }

static std::string readFile(const std::string& path)
{
	std::ifstream in(path, std::ios::binary);
	if(!in)
		return std::string();
	std::stringstream ss;
	ss << in.rdbuf();
	return ss.str();
}

static std::string saveXml(const pugi::xml_document& doc)
{
	std::stringstream ss;
	doc.save(ss, "\t");
	return ss.str();
}

static MetaDataListType argMdType(const Fields& f, size_t i)
{
	const std::string& s = arg(f, i);
	if(s == "game") return GAME_METADATA;
	if(s == "folder") return FOLDER_METADATA;
	throw ProtocolError("bad metadata type \"" + s + "\"");
}

// Utils::String -----------------------------------------------------------------

static Fields strCommand(const std::string& cmd, const Fields& f)
{
	using namespace Utils::String;
	if(cmd == "str.chars2unicode")
	{
		size_t cursor = (size_t)argI(f, 2);
		unsigned int u = chars2Unicode(arg(f, 1), cursor);
		return { fmtU(u), fmtU(cursor) };
	}
	if(cmd == "str.unicode2chars") return { unicode2Chars((unsigned int)argI(f, 1)) };
	if(cmd == "str.nextcursor") return { fmtU(nextCursor(arg(f, 1), (size_t)argI(f, 2))) };
	if(cmd == "str.prevcursor") return { fmtU(prevCursor(arg(f, 1), (size_t)argI(f, 2))) };
	if(cmd == "str.movecursor") return { fmtU(moveCursor(arg(f, 1), (size_t)argI(f, 2), (int)argI(f, 3))) };
	if(cmd == "str.tolower") return { toLower(arg(f, 1)) };
	if(cmd == "str.toupper") return { toUpper(arg(f, 1)) };
	if(cmd == "str.trim") return { trim(arg(f, 1)) };
	if(cmd == "str.replace") return { replace(arg(f, 1), arg(f, 2), arg(f, 3)) };
	if(cmd == "str.startswith") return { fmtB(startsWith(arg(f, 1), arg(f, 2))) };
	if(cmd == "str.endswith") return { fmtB(endsWith(arg(f, 1), arg(f, 2))) };
	if(cmd == "str.removeparenthesis") return { removeParenthesis(arg(f, 1)) };
	if(cmd == "str.delimitedtovector") return delimitedStringToVector(arg(f, 1), arg(f, 2), argB(f, 3));
	if(cmd == "str.vectortodelimited")
	{
		stringVector v(f.begin() + 2, f.end());
		return { vectorToDelimitedString(v, arg(f, 1)) };
	}
	if(cmd == "str.scramble") return { scramble(arg(f, 1), arg(f, 2)) };
	throw ProtocolError("unknown command " + cmd);
}

// Utils::FileSystem -------------------------------------------------------------

static Fields fsCommand(const std::string& cmd, const Fields& f)
{
	using namespace Utils::FileSystem;
	if(cmd == "fs.sethome") { setHomePath(arg(f, 1)); return {}; }
	if(cmd == "fs.gethome") return { getHomePath() };
	if(cmd == "fs.getcwd") return { getCWDPath() };
	if(cmd == "fs.preferred") return { getPreferredPath(arg(f, 1)) };
	if(cmd == "fs.generic") return { getGenericPath(arg(f, 1)) };
	if(cmd == "fs.escaped") return { getEscapedPath(arg(f, 1)) };
	if(cmd == "fs.canonical") return { getCanonicalPath(arg(f, 1)) };
	if(cmd == "fs.absolute") return { getAbsolutePath(arg(f, 1), arg(f, 2)) };
	if(cmd == "fs.parent") return { getParent(arg(f, 1)) };
	if(cmd == "fs.filename") return { getFileName(arg(f, 1)) };
	if(cmd == "fs.stem") return { getStem(arg(f, 1)) };
	if(cmd == "fs.extension") return { getExtension(arg(f, 1)) };
	if(cmd == "fs.resolverelative") return { resolveRelativePath(arg(f, 1), arg(f, 2), argB(f, 3), argB(f, 4)) };
	if(cmd == "fs.createrelative") return { createRelativePath(arg(f, 1), arg(f, 2), argB(f, 3), argB(f, 4)) };
	if(cmd == "fs.removecommon")
	{
		bool contains = false;
		std::string r = removeCommonPath(arg(f, 1), arg(f, 2), contains, argB(f, 3));
		return { r, fmtB(contains) };
	}
	if(cmd == "fs.resolvesymlink") return { resolveSymlink(arg(f, 1)) };
	if(cmd == "fs.exists") return { fmtB(exists(arg(f, 1))) };
	if(cmd == "fs.isabsolute") return { fmtB(isAbsolute(arg(f, 1))) };
	if(cmd == "fs.isregularfile") return { fmtB(isRegularFile(arg(f, 1))) };
	if(cmd == "fs.isdirectory") return { fmtB(isDirectory(arg(f, 1))) };
	if(cmd == "fs.issymlink") return { fmtB(isSymlink(arg(f, 1))) };
	if(cmd == "fs.ishidden") return { fmtB(isHidden(arg(f, 1))) };
	if(cmd == "fs.isexecutable") return { fmtB(isExecutable(arg(f, 1))) };
	if(cmd == "fs.createdirectory") return { fmtB(createDirectory(arg(f, 1))) };
	if(cmd == "fs.removefile") return { fmtB(removeFile(arg(f, 1))) };
	if(cmd == "fs.dircontent")
	{
		stringList l = getDirContent(arg(f, 1), argB(f, 2));
		return Fields(l.begin(), l.end());
	}
	if(cmd == "fs.pathlist")
	{
		stringList l = getPathList(arg(f, 1));
		return Fields(l.begin(), l.end());
	}
	throw ProtocolError("unknown command " + cmd);
}

// Utils::Time -------------------------------------------------------------------

static Fields tmFields(const tm& t)
{
	return { fmtI(t.tm_year), fmtI(t.tm_mon), fmtI(t.tm_mday), fmtI(t.tm_hour), fmtI(t.tm_min), fmtI(t.tm_sec),
		fmtI(t.tm_wday), fmtI(t.tm_yday), fmtI(t.tm_isdst) };
}

static Fields dateTimeFields(const Utils::Time::DateTime& dt)
{
	Fields out = { fmtI((long long)dt.getTime()), dt.getIsoString() };
	Fields t = tmFields(dt.getTimeStruct());
	out.insert(out.end(), t.begin(), t.end());
	return out;
}

static Fields timeCommand(const std::string& cmd, const Fields& f)
{
	using namespace Utils::Time;
	if(cmd == "time.stringtotime") return { fmtI((long long)stringToTime(arg(f, 1), arg(f, 2))) };
	if(cmd == "time.timetostring")
	{
		time_t t = (time_t)argI(f, 1);
		return { timeToString(t, arg(f, 2)) };
	}
	if(cmd == "time.datetime_iso") return dateTimeFields(DateTime(arg(f, 1)));
	if(cmd == "time.datetime_time")
	{
		time_t t = (time_t)argI(f, 1);
		return dateTimeFields(DateTime(t));
	}
	if(cmd == "time.duration")
	{
		time_t t = (time_t)argI(f, 1);
		Duration d(t);
		return { fmtU(d.getDays()), fmtU(d.getHours()), fmtU(d.getMinutes()), fmtU(d.getSeconds()) };
	}
	if(cmd == "time.daysinmonth") return { fmtI(daysInMonth((int)argI(f, 1), (int)argI(f, 2))) };
	if(cmd == "time.daysinyear") return { fmtI(daysInYear((int)argI(f, 1))) };
	if(cmd == "time.blankdate") return { fmtI((long long)BLANK_DATE) };
	throw ProtocolError("unknown command " + cmd);
}

// Settings --------------------------------------------------------------------

static Fields settingsCommand(const std::string& cmd, const Fields& f)
{
	Settings* s = Settings::getInstance();
	if(cmd == "settings.load") { s->loadFile(); return {}; }
	if(cmd == "settings.save")
	{
		s->saveFile();
		return { readFile(Utils::FileSystem::getHomePath() + "/.emulationstation/es_settings.cfg") };
	}
	if(cmd == "settings.getbool") return { fmtB(s->getBool(arg(f, 1))) };
	if(cmd == "settings.getint") return { fmtI(s->getInt(arg(f, 1))) };
	if(cmd == "settings.getfloat") return { fmtF(s->getFloat(arg(f, 1))) };
	if(cmd == "settings.getstring") return { s->getString(arg(f, 1)) };
	if(cmd == "settings.getmap")
	{
		Fields out;
		for(auto& kv : s->getMap(arg(f, 1)))
			out.push_back(kv.first + "=" + fmtI(kv.second));
		return out;
	}
	if(cmd == "settings.setbool") { s->setBool(arg(f, 1), argB(f, 2)); return {}; }
	if(cmd == "settings.setint") { s->setInt(arg(f, 1), (int)argI(f, 2)); return {}; }
	if(cmd == "settings.setfloat") { s->setFloat(arg(f, 1), argF(f, 2)); return {}; }
	if(cmd == "settings.setstring") { s->setString(arg(f, 1), arg(f, 2)); return {}; }
	if(cmd == "settings.setmap")
	{
		std::map<std::string, int> m;
		for(size_t i = 2; i < f.size(); i++)
		{
			size_t eq = f[i].find('=');
			if(eq == std::string::npos)
				throw ProtocolError("bad map entry \"" + f[i] + "\"");
			m[f[i].substr(0, eq)] = atoi(f[i].c_str() + eq + 1);
		}
		s->setMap(arg(f, 1), m);
		return {};
	}
	if(cmd == "settings.dump")
	{
		// Every value of every map, in map order: "<type> <name> <value>".
		Fields out;
		for(auto& kv : s->mBoolMap) out.push_back("bool " + kv.first + " " + fmtB(kv.second));
		for(auto& kv : s->mIntMap) out.push_back("int " + kv.first + " " + fmtI(kv.second));
		for(auto& kv : s->mFloatMap) out.push_back("float " + kv.first + " " + fmtF(kv.second));
		for(auto& kv : s->mStringMap) out.push_back("string " + kv.first + " " + kv.second);
		for(auto& kv : s->mMapIntMap)
		{
			std::string line = "map " + kv.first;
			for(auto& e : kv.second)
				line += " " + e.first + "=" + fmtI(e.second);
			out.push_back(line);
		}
		return out;
	}
	throw ProtocolError("unknown command " + cmd);
}

// pugixml (the XML layer every ES file goes through) ------------------------------

static Fields pugiCommand(const std::string& cmd, const Fields& f)
{
	if(cmd == "pugi.roundtrip")
	{
		// parse_default, then save_file's format (tab indent, format_default)
		const std::string& text = arg(f, 1);
		pugi::xml_document doc;
		pugi::xml_parse_result res = doc.load_buffer(text.data(), text.size());
		if(!res)
			return { "error", res.description(), fmtI((long long)res.offset) };
		return { "ok", saveXml(doc) };
	}
	pugi::xml_document doc;
	pugi::xml_attribute attr = doc.append_child("a").append_attribute("v");
	if(cmd == "pugi.as_int") { attr.set_value(arg(f, 1).c_str()); return { fmtI(attr.as_int()) }; }
	if(cmd == "pugi.as_uint") { attr.set_value(arg(f, 1).c_str()); return { fmtU(attr.as_uint()) }; }
	if(cmd == "pugi.as_float") { attr.set_value(arg(f, 1).c_str()); return { fmtF(attr.as_float()) }; }
	if(cmd == "pugi.as_double") { attr.set_value(arg(f, 1).c_str()); return { fmtD(attr.as_double()) }; }
	if(cmd == "pugi.as_bool") { attr.set_value(arg(f, 1).c_str()); return { fmtB(attr.as_bool()) }; }
	if(cmd == "pugi.format_int") { attr.set_value((int)argI(f, 1)); return { attr.value() }; }
	if(cmd == "pugi.format_float")
	{
		// argument: the float's bit pattern
		uint32_t bits = (uint32_t)argI(f, 1);
		float v;
		memcpy(&v, &bits, sizeof(v));
		attr.set_value(v);
		return { attr.value() };
	}
	if(cmd == "pugi.format_double")
	{
		uint64_t bits = (uint64_t)strtoull(arg(f, 1).c_str(), nullptr, 10);
		double v;
		memcpy(&v, &bits, sizeof(v));
		attr.set_value(v);
		return { attr.value() };
	}
	throw ProtocolError("unknown command " + cmd);
}

// ThemeData -----------------------------------------------------------------------

static std::string propertyTypeName(ThemeData::ElementPropertyType t)
{
	switch(t)
	{
		case ThemeData::RESOLUTION_RECT: return "RESOLUTION_RECT";
		case ThemeData::RESOLUTION_PAIR: return "RESOLUTION_PAIR";
		case ThemeData::RESOLUTION_FLOAT: return "RESOLUTION_FLOAT";
		case ThemeData::NORMALIZED_RECT: return "NORMALIZED_RECT";
		case ThemeData::NORMALIZED_PAIR: return "NORMALIZED_PAIR";
		case ThemeData::PATH: return "PATH";
		case ThemeData::STRING: return "STRING";
		case ThemeData::COLOR: return "COLOR";
		case ThemeData::FLOAT: return "FLOAT";
		case ThemeData::BOOLEAN: return "BOOLEAN";
	}
	return "?";
}

// A property as ES's consumers read it (get<T> of the slot its type fills).
static std::string themeProperty(const ThemeData::ThemeElement& elem, const std::string& name)
{
	const ThemeData::ThemeElement::Property& p = elem.properties.at(name);
	auto typeMap = ThemeData::sElementMap.find(elem.type);
	if(typeMap == ThemeData::sElementMap.cend())
		return "?";
	auto t = typeMap->second.find(name);
	if(t == typeMap->second.cend())
		return "?";
	switch(t->second)
	{
		case ThemeData::RESOLUTION_RECT:
		case ThemeData::NORMALIZED_RECT: return fmtV4(p.r);
		case ThemeData::RESOLUTION_PAIR:
		case ThemeData::NORMALIZED_PAIR: return fmtV2(p.v);
		case ThemeData::RESOLUTION_FLOAT:
		case ThemeData::FLOAT: return fmtF(p.f);
		case ThemeData::PATH:
		case ThemeData::STRING: return p.s;
		case ThemeData::COLOR: return fmtHex(p.i);
		case ThemeData::BOOLEAN: return fmtB(p.b);
	}
	return "?";
}

static Fields themeCommand(const std::string& cmd, const Fields& f)
{
	if(cmd == "theme.load")
	{
		// args: path, then "key=value" system variables
		std::map<std::string, std::string> sysData;
		for(size_t i = 2; i < f.size(); i++)
		{
			size_t eq = f[i].find('=');
			if(eq == std::string::npos)
				throw ProtocolError("bad variable \"" + f[i] + "\"");
			sysData[f[i].substr(0, eq)] = f[i].substr(eq + 1);
		}
		ThemeData theme;
		try
		{
			theme.loadFile(sysData, arg(f, 1));
		}
		catch(ThemeException& e)
		{
			return { "error", e.what() };
		}
		// Dump: views (map order), their elements (map order) with type,
		// extra flag and properties (map order), then the variables.
		std::string dump;
		for(auto& view : theme.mViews)
		{
			dump += "view " + view.first + "\n";
			for(auto& elem : view.second.elements)
			{
				dump += " element " + elem.first + " " + elem.second.type + " extra=" + fmtB(elem.second.extra) + "\n";
				for(auto& prop : elem.second.properties)
					dump += "  " + prop.first + " = " + themeProperty(elem.second, prop.first) + "\n";
			}
		}
		for(auto& var : theme.mVariables)
			dump += "var " + var.first + " = " + var.second + "\n";
		Fields out = { "ok", dump };
		// The keys in parse order (orderedKeys), one field per view.
		for(auto& view : theme.mViews)
		{
			std::string keys = view.first + ":";
			for(auto& k : view.second.orderedKeys)
				keys += " " + k;
			out.push_back(keys);
		}
		return out;
	}
	if(cmd == "theme.elementmap")
	{
		Fields out;
		for(auto& t : ThemeData::sElementMap)
			for(auto& p : t.second)
				out.push_back(t.first + " " + p.first + " " + propertyTypeName(p.second));
		return out;
	}
	if(cmd == "theme.supported")
	{
		Fields out;
		for(auto& v : ThemeData::sSupportedViews) out.push_back("view " + v);
		for(auto& v : ThemeData::sSupportedFeatures) out.push_back("feature " + v);
		return out;
	}
	throw ProtocolError("unknown command " + cmd);
}

// MetaData ----------------------------------------------------------------------

static const char* mdTypeName(MetaDataType t)
{
	switch(t)
	{
		case MD_STRING: return "MD_STRING";
		case MD_INT: return "MD_INT";
		case MD_FLOAT: return "MD_FLOAT";
		case MD_BOOL: return "MD_BOOL";
		case MD_MULTILINE_STRING: return "MD_MULTILINE_STRING";
		case MD_PATH: return "MD_PATH";
		case MD_RATING: return "MD_RATING";
		case MD_DATE: return "MD_DATE";
		case MD_TIME: return "MD_TIME";
	}
	return "?";
}

static Fields metaDataFields(const MetaDataList& md)
{
	Fields out;
	for(auto& decl : md.getMDD())
		out.push_back(decl.key + "=" + md.get(decl.key));
	return out;
}

static Fields metaDataCommand(const std::string& cmd, const Fields& f)
{
	if(cmd == "md.decls")
	{
		Fields out;
		for(auto& d : getMDDByType(argMdType(f, 1)))
			out.push_back(d.key + "|" + mdTypeName(d.type) + "|" + d.defaultValue + "|" + fmtB(d.isStatistic) + "|" +
				d.displayName + "|" + d.displayPrompt);
		return out;
	}
	if(cmd == "md.roundtrip")
	{
		// args: type, XML text of one element, relativeTo, ignoreDefaults
		const std::string& text = arg(f, 2);
		pugi::xml_document in;
		pugi::xml_parse_result res = in.load_buffer(text.data(), text.size());
		if(!res)
			throw ProtocolError(std::string("bad XML: ") + res.description());
		pugi::xml_node node = in.first_child();
		MetaDataList md = MetaDataList::createFromXML(argMdType(f, 1), node, arg(f, 3));
		pugi::xml_document out;
		pugi::xml_node parent = out.append_child(node.name());
		md.appendToXML(parent, argB(f, 4), arg(f, 3));
		Fields result = { saveXml(out), fmtB(md.wasChanged()) };
		Fields values = metaDataFields(md);
		result.insert(result.end(), values.begin(), values.end());
		return result;
	}
	if(cmd == "md.getint" || cmd == "md.getfloat")
	{
		// args: type, key, value
		MetaDataList md(argMdType(f, 1));
		md.set(arg(f, 2), arg(f, 3));
		if(cmd == "md.getint")
			return { fmtI(md.getInt(arg(f, 2))) };
		return { fmtF(md.getFloat(arg(f, 2))) };
	}
	throw ProtocolError("unknown command " + cmd);
}

// PlatformId --------------------------------------------------------------------

static Fields platformCommand(const std::string& cmd, const Fields& f)
{
	if(cmd == "platform.count") return { fmtI(PlatformIds::PLATFORM_COUNT) };
	if(cmd == "platform.name")
		return { PlatformIds::getPlatformName((PlatformIds::PlatformId)argI(f, 1)) };
	if(cmd == "platform.id") return { fmtI(PlatformIds::getPlatformId(arg(f, 1).c_str())) };
	throw ProtocolError("unknown command " + cmd);
}

// InputConfig -----------------------------------------------------------------

static Input argInput(const Fields& f, size_t i)
{
	return Input((int)argI(f, i), stringToInputType(arg(f, i + 1)), (int)argI(f, i + 2),
		(int)argI(f, i + 3), true);
}

static Fields inputCommand(const std::string& cmd, const Fields& f)
{
	if(cmd == "input.typetostring")
		return { inputTypeToString((InputType)argI(f, 1)) };
	if(cmd == "input.stringtotype") return { fmtI(stringToInputType(arg(f, 1))) };
	if(cmd == "input.string")
	{
		Input in = argInput(f, 1);
		return { in.string() };
	}
	if(cmd == "input.config")
	{
		// args: deviceId, deviceName, deviceGUID, XML of <inputConfig>, then
		// queries: "mappedto <device> <type> <id> <value>",
		// "mappedlike <name> <device> <type> <id> <value>",
		// "ismappedto <name> <device> <type> <id> <value>", "byname <name>"
		InputConfig config((int)argI(f, 1), arg(f, 2), arg(f, 3));
		const std::string& text = arg(f, 4);
		pugi::xml_document in;
		pugi::xml_parse_result res = in.load_buffer(text.data(), text.size());
		if(!res)
			throw ProtocolError(std::string("bad XML: ") + res.description());
		pugi::xml_node node = in.first_child();
		config.loadFromXML(node);
		pugi::xml_document out;
		pugi::xml_node list = out.append_child("inputList");
		config.writeToXML(list);
		Fields result = { saveXml(out), fmtB(config.isConfigured()) };
		for(size_t i = 5; i < f.size(); i++)
		{
			// queries are space separated inside the field
			Fields words;
			std::istringstream ss(f[i]);
			std::string w;
			while(ss >> w)
				words.push_back(w);
			if(words.empty())
				throw ProtocolError("empty query");
			std::string r;
			if(words[0] == "mappedto" && words.size() == 5)
			{
				Fields qf = { "", words[1], words[2], words[3], words[4] };
				std::vector<std::string> names = config.getMappedTo(argInput(qf, 1));
				for(size_t n = 0; n < names.size(); n++)
					r += (n == 0 ? "" : " ") + names[n];
			}
			else if((words[0] == "mappedlike" || words[0] == "ismappedto") && words.size() == 6)
			{
				Fields qf = { "", words[2], words[3], words[4], words[5] };
				Input input = argInput(qf, 1);
				r = fmtB(words[0] == "mappedlike" ? config.isMappedLike(words[1], input) : config.isMappedTo(words[1], input));
			}
			else if(words[0] == "byname" && words.size() == 2)
			{
				Input input;
				bool found = config.getInputByName(words[1], &input);
				r = fmtB(found);
				if(found)
					r += " " + fmtI(input.device) + " " + inputTypeToString(input.type) + " " +
						fmtI(input.id) + " " + fmtI(input.value) + " " + fmtB(input.configured);
			}
			else
				throw ProtocolError("bad query \"" + f[i] + "\"");
			result.push_back(r);
		}
		return result;
	}
	throw ProtocolError("unknown command " + cmd);
}

// MameNames --------------------------------------------------------------------

static Fields mameCommand(const std::string& cmd, const Fields& f)
{
	if(!MameNames::sInstance)
		MameNames::init();
	MameNames* m = MameNames::getInstance();
	if(cmd == "mame.realname") return { m->getRealName(arg(f, 1)) };
	if(cmd == "mame.isbios") return { fmtB(m->isBios(arg(f, 1))) };
	if(cmd == "mame.isdevice") return { fmtB(m->isDevice(arg(f, 1))) };
	throw ProtocolError("unknown command " + cmd);
}

// Font -------------------------------------------------------------------------

static Alignment argAlignment(const Fields& f, size_t i)
{
	const std::string& s = arg(f, i);
	if(s == "left") return ALIGN_LEFT;
	if(s == "center") return ALIGN_CENTER;
	if(s == "right") return ALIGN_RIGHT;
	throw ProtocolError("bad alignment \"" + s + "\"");
}

static Fields fontCommand(const std::string& cmd, const Fields& f)
{
	// Every request gets a fresh font (nothing keeps the shared_ptr), so the
	// glyph atlas only holds the glyphs this request asked for.
	std::shared_ptr<Font> font = Font::get((int)argI(f, 2), arg(f, 1));
	if(cmd == "font.size") return { fmtV2(font->sizeText(arg(f, 3), argF(f, 4))) };
	if(cmd == "font.sizecodepoint") return { fmtV2(font->sizeCodePoint((unsigned int)argI(f, 3), argF(f, 4))) };
	if(cmd == "font.wrap") return { font->wrapText(arg(f, 3), argF(f, 4)) };
	if(cmd == "font.sizewrapped") return { fmtV2(font->sizeWrappedText(arg(f, 3), argF(f, 4), argF(f, 5))) };
	if(cmd == "font.cursoroffset")
		return { fmtV2(font->getWrappedTextCursorOffset(arg(f, 3), argF(f, 4), (size_t)argI(f, 5), argF(f, 6))) };
	if(cmd == "font.height") return { fmtF(font->getHeight(argF(f, 3))) };
	if(cmd == "font.letterheight") return { fmtF(font->getLetterHeight()) };
	if(cmd == "font.glyphs")
	{
		// args: code points; metrics of each glyph as getGlyph builds them
		Fields out;
		for(size_t i = 3; i < f.size(); i++)
		{
			Font::Glyph* g = font->getGlyph((unsigned int)strtoul(f[i].c_str(), nullptr, 10));
			if(!g)
			{
				out.push_back("none");
				continue;
			}
			out.push_back(fmtV2(g->texPos) + " " + fmtV2(g->texSize) + " " + fmtV2(g->advance) + " " + fmtV2(g->bearing));
		}
		out.push_back("maxGlyphHeight " + fmtI(font->mMaxGlyphHeight));
		return out;
	}
	if(cmd == "font.cache")
	{
		// args: text, offsetX, offsetY, color (hex), xLen, alignment, lineSpacing
		unsigned int color = (unsigned int)strtoul(arg(f, 6).c_str(), nullptr, 16);
		TextCache* cache = font->buildTextCache(arg(f, 3), Vector2f(argF(f, 4), argF(f, 5)), color, argF(f, 7),
			argAlignment(f, 8), argF(f, 9));
		Fields out = { fmtV2(cache->metrics.size) };
		for(auto& list : cache->vertexLists)
		{
			std::string line = "list " + fmtU(list.verts.size());
			for(auto& v : list.verts)
				line += " | " + fmtV2(v.pos) + " " + fmtV2(v.tex) + " " + fmtHex(v.col);
			out.push_back(line);
		}
		delete cache;
		return out;
	}
	throw ProtocolError("unknown command " + cmd);
}

// TextureData (SVG rasterization) ------------------------------------------------

namespace Renderer
{
	// renderer_stub.cpp: the pixels of the last RGBA texture created.
	extern std::vector<unsigned char> lastTexturePixels;
}

static Fields textureCommand(const std::string& cmd, const Fields& f)
{
	if(cmd == "texture.svgsize")
	{
		// args: path, sourceWidth, sourceHeight (0 0: not set)
		TextureData td(false);
		td.initFromPath(arg(f, 1));
		float w = argF(f, 2), h = argF(f, 3);
		if(w != 0.0f || h != 0.0f)
			td.setSourceSize(w, h);
		bool ok = td.load();
		return { fmtB(ok), fmtU(td.width()), fmtU(td.height()), fmtF(td.sourceWidth()), fmtF(td.sourceHeight()) };
	}
	if(cmd == "texture.svgpixels")
	{
		// args: path, sourceWidth, sourceHeight (0 0: not set), output file.
		// Loads the SVG, then rasterizes it again at the source size like
		// TextureResource::rasterizeAt (setSourceSize only applies to a
		// texture known to be scalable, i.e. loaded once), uploads it
		// (renderer_stub.cpp keeps the pixels handed to createTexture) and
		// writes the RGBA pixels, rows bottom-up as ES uploads them, to the
		// output file.
		TextureData td(false);
		td.initFromPath(arg(f, 1));
		bool ok = td.load();
		float w = argF(f, 2), h = argF(f, 3);
		if(ok && (w != 0.0f || h != 0.0f))
		{
			td.setSourceSize(w, h);
			ok = td.load();
		}
		ok = ok && td.uploadAndBind();
		const std::vector<unsigned char>& pixels = Renderer::lastTexturePixels;
		std::ofstream out(arg(f, 4), std::ios::binary | std::ios::trunc);
		if(ok)
			out.write((const char*)pixels.data(), (std::streamsize)pixels.size());
		return { fmtB(ok), fmtU(td.width()), fmtU(td.height()) };
	}
	throw ProtocolError("unknown command " + cmd);
}

// SystemData, FileData, Gamelist, FileSorts --------------------------------------

static std::map<std::string, SystemData*> sSystems;

static SystemData* argSystem(const Fields& f, size_t i)
{
	auto it = sSystems.find(arg(f, i));
	if(it == sSystems.cend())
		throw ProtocolError("unknown system \"" + arg(f, i) + "\"");
	return it->second;
}

static void dumpFile(FileData* file, int depth, std::string& out)
{
	out += std::string(depth, ' ') + (file->getType() == GAME ? "game " : file->getType() == FOLDER ? "folder " : "placeholder ") +
		file->getPath() + "\n";
	for(auto& decl : file->metadata.getMDD())
	{
		const std::string& v = file->metadata.get(decl.key);
		if(v != decl.defaultValue)
			out += std::string(depth, ' ') + "  " + decl.key + "=" + v + "\n";
	}
	for(auto child : file->getChildren())
		dumpFile(child, depth + 1, out);
}

static FileData* findFile(FileData* folder, const std::string& path)
{
	if(folder->getPath() == path)
		return folder;
	for(auto child : folder->getChildren())
	{
		FileData* found = findFile(child, path);
		if(found)
			return found;
	}
	return nullptr;
}

static Fields systemCommand(const std::string& cmd, const Fields& f)
{
	if(cmd == "system.create")
	{
		// args: name, fullName, startPath, extensions (space separated),
		// platforms (space separated names), themeFolder, command
		// FileData::getDisplayName of arcade systems needs MameNames (main.cpp
		// initializes it at startup)
		if(!MameNames::sInstance)
			MameNames::init();
		SystemEnvironmentData* env = new SystemEnvironmentData;
		env->mStartPath = arg(f, 3);
		std::istringstream exts(arg(f, 4));
		std::string w;
		while(exts >> w)
			env->mSearchExtensions.push_back(w);
		std::istringstream platforms(arg(f, 5));
		while(platforms >> w)
			env->mPlatformIds.push_back(PlatformIds::getPlatformId(w.c_str()));
		env->mLaunchCommand = arg(f, 7);
		SystemData* system = new SystemData(arg(f, 1), arg(f, 2), env, arg(f, 6));
		sSystems[arg(f, 1)] = system;
		return { fmtU(system->getGameCount()), fmtU(system->getDisplayedGameCount()) };
	}
	if(cmd == "system.dump")
	{
		std::string out;
		dumpFile(argSystem(f, 1)->getRootFolder(), 0, out);
		return { out };
	}
	if(cmd == "system.sort")
	{
		// args: system, index into FileSorts::SortTypes
		SystemData* system = argSystem(f, 1);
		size_t index = (size_t)argI(f, 2);
		if(index >= FileSorts::SortTypes.size())
			throw ProtocolError("bad sort index");
		system->getRootFolder()->sort(FileSorts::SortTypes.at(index));
		std::string out;
		dumpFile(system->getRootFolder(), 0, out);
		return { system->getRootFolder()->getSortDescription(), out };
	}
	if(cmd == "system.sorttypes")
	{
		Fields out;
		for(auto& t : FileSorts::SortTypes)
			out.push_back(t.description + " " + fmtB(t.ascending));
		return out;
	}
	if(cmd == "system.setmeta")
	{
		// args: system, file path, key, value
		FileData* file = findFile(argSystem(f, 1)->getRootFolder(), arg(f, 2));
		if(!file)
			throw ProtocolError("unknown file \"" + arg(f, 2) + "\"");
		file->metadata.set(arg(f, 3), arg(f, 4));
		return {};
	}
	if(cmd == "system.files")
	{
		// args: system, type mask, displayedOnly
		Fields out;
		for(auto file : argSystem(f, 1)->getRootFolder()->getFilesRecursive((unsigned int)argI(f, 2), argB(f, 3)))
			out.push_back(file->getPath());
		return out;
	}
	if(cmd == "system.names")
	{
		// getName, getDisplayName, getCleanName, getKey of a file
		FileData* file = findFile(argSystem(f, 1)->getRootFolder(), arg(f, 2));
		if(!file)
			throw ProtocolError("unknown file \"" + arg(f, 2) + "\"");
		return { file->getName(), file->getDisplayName(), file->getCleanName(), file->getKey(),
			fmtB(file->isArcadeAsset()) };
	}
	if(cmd == "system.update")
	{
		SystemData* system = argSystem(f, 1);
		updateGamelist(system);
		waitForGamelistWrites();
		return { system->getGamelistPath(true), readFile(system->getGamelistPath(true)) };
	}
	throw ProtocolError("unknown command " + cmd);
}

// Launch commands ---------------------------------------------------------------

// Batocera's Utils::String::replace (batocera-emulationstation
// es-core/src/utils/StringUtil.cpp): unlike ES's, it goes on after each
// replacement, so a replacement holding the pattern (`"` -> `\"`) does not
// loop forever.
static std::string batoceraReplace(const std::string& _string, const std::string& _replace, const std::string& _with)
{
	if (_string.empty() || _replace.empty())
		return _string;

	std::string string = _string;
	size_t pos = 0;
	while ((pos = string.find(_replace, pos)) != std::string::npos)
	{
		string = string.replace(pos, _replace.length(), _with.c_str(), _with.length());
		pos += _with.length();
	}
	return string;
}

// Batocera's formatCommandLineArgument (batocera-emulationstation
// es-app/src/FileData.cpp, Batocera 43), copied as is.
static std::string batoceraFormatCommandLineArgument(const std::string& name)
{
	if (name.find(" ") != std::string::npos)
		return "\"" + batoceraReplace(name, "\"", "\\\"") + "\"";

	return batoceraReplace(name, "\"", "\\\"");
}

static Fields launchCommand(const std::string& cmd, const Fields& f)
{
	using namespace Utils::FileSystem;
	using Utils::String::replace;
	// ES's FileData::launchGame (FileData.cpp:290-298): template, path
	if(cmd == "launch.es")
	{
		std::string command = arg(f, 1);
		const std::string path = arg(f, 2);
		const std::string rom      = getEscapedPath(path);
		const std::string basename = getStem(path);
		const std::string rom_raw  = getPreferredPath(path);

		command = replace(command, "%ROM%", rom);
		command = replace(command, "%BASENAME%", basename);
		command = replace(command, "%ROM_RAW%", rom_raw);
		return { command };
	}
	// Batocera's FileData::getlaunchCommand substitutions, in its order
	// (batocera-emulationstation es-app/src/FileData.cpp, Batocera 43):
	// template, path, system, emulator, core, home, game name, system full
	// name, game info file ("" when none), controllers, netplay
	if(cmd == "launch.batocera")
	{
		std::string command = arg(f, 1);
		const std::string path = arg(f, 2);
		const std::string rom = getEscapedPath(path);
		const std::string basename = getStem(path);
		const std::string rom_raw = getPreferredPath(path);
		const std::string fileInfo = arg(f, 9);

		command = batoceraReplace(command, "%SYSTEM%", arg(f, 3));
		command = batoceraReplace(command, "%ROM%", rom);
		command = batoceraReplace(command, "%BASENAME%", basename);
		command = batoceraReplace(command, "%ROM_RAW%", rom_raw);
		command = batoceraReplace(command, "%EMULATOR%", arg(f, 4));
		command = batoceraReplace(command, "%CORE%", arg(f, 5));
		command = batoceraReplace(command, "%HOME%", arg(f, 6));
		command = batoceraReplace(command, "%GAMENAME%", batoceraFormatCommandLineArgument(arg(f, 7)));
		command = batoceraReplace(command, "%SYSTEMNAME%", batoceraFormatCommandLineArgument(arg(f, 8)));
		command = batoceraReplace(command, "%GAMEINFOXML%", fileInfo.empty() ? std::string() : getEscapedPath(fileInfo));
		command = batoceraReplace(command, "%CONTROLLERSCONFIG%", arg(f, 10));
		command = batoceraReplace(command, "%NETPLAY%", arg(f, 11));
		return { command };
	}
	throw ProtocolError("unknown command " + cmd);
}

// Main loop ----------------------------------------------------------------------

static Fields dispatch(const Fields& f)
{
	const std::string& cmd = f[0];
	if(cmd == "ping") return { "pong" };
	if(cmd.compare(0, 4, "str.") == 0) return strCommand(cmd, f);
	if(cmd.compare(0, 3, "fs.") == 0) return fsCommand(cmd, f);
	if(cmd.compare(0, 7, "launch.") == 0) return launchCommand(cmd, f);
	if(cmd.compare(0, 5, "time.") == 0) return timeCommand(cmd, f);
	if(cmd.compare(0, 9, "settings.") == 0) return settingsCommand(cmd, f);
	if(cmd.compare(0, 5, "pugi.") == 0) return pugiCommand(cmd, f);
	if(cmd.compare(0, 6, "theme.") == 0) return themeCommand(cmd, f);
	if(cmd.compare(0, 3, "md.") == 0) return metaDataCommand(cmd, f);
	if(cmd.compare(0, 9, "platform.") == 0) return platformCommand(cmd, f);
	if(cmd.compare(0, 6, "input.") == 0) return inputCommand(cmd, f);
	if(cmd.compare(0, 5, "mame.") == 0) return mameCommand(cmd, f);
	if(cmd.compare(0, 5, "font.") == 0) return fontCommand(cmd, f);
	if(cmd.compare(0, 8, "texture.") == 0) return textureCommand(cmd, f);
	if(cmd.compare(0, 7, "system.") == 0) return systemCommand(cmd, f);
	throw ProtocolError("unknown command " + cmd);
}

int main(int, char* argv[])
{
	Utils::FileSystem::setExePath(argv[0]);
	const char* home = getenv("ES_HARNESS_HOME");
	if(home && *home)
		Utils::FileSystem::setHomePath(home);

	std::string line;
	while(std::getline(std::cin, line))
	{
		Fields f = split(line);
		std::string response;
		try
		{
			Fields result = dispatch(f);
			response = "ok";
			for(auto& r : result)
				response += "\t" + escape(r);
		}
		catch(ProtocolError& e)
		{
			response = "err\t" + escape(e.what());
		}
		catch(std::exception& e)
		{
			response = "ex\t" + escape(e.what());
		}
		std::cout << response << "\n";
		std::cout.flush();
	}
	return 0;
}
