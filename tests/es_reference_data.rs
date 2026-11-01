//! Differential tests of the small data-model tables and XML round trips
//! against the reference EmulationStation: `MetaDataList` (declarations,
//! `createFromXML` / `appendToXML`, `getInt` / `getFloat`), `PlatformIds`,
//! `InputConfig` (XML round trip and lookups) and `MameNames`. Skipped when
//! the reference is not built (see `docs/es-reference.md`).

mod es_reference;

use es_reference::{Diff, Harness, fmt_b, fmt_f, iterations, rng};
use misterstation::app::meta_data::{
    self, FolderMetadata, GameMetadata, MetaDataList, MetaDataListType, MetaDataType,
};
use misterstation::app::platform_id::{self, PlatformId};
use misterstation::core::input_config::{
    Input, InputConfig, InputType, input_type_to_string, string_to_input_type,
};
use misterstation::core::mame_names;
use misterstation::core::utils::file_system_util as fsu;
use misterstation::core::utils::pugixml::XmlDocument;
use misterstation::core::utils::xml_writer::{Document, Element, Node};
use rand::Rng;
use rand::rngs::StdRng;
use rand::seq::IndexedRandom;

fn md_type_name(t: MetaDataType) -> &'static str {
    match t {
        MetaDataType::MdString => "MD_STRING",
        MetaDataType::MdInt => "MD_INT",
        MetaDataType::MdFloat => "MD_FLOAT",
        MetaDataType::MdBool => "MD_BOOL",
        MetaDataType::MdMultilineString => "MD_MULTILINE_STRING",
        MetaDataType::MdPath => "MD_PATH",
        MetaDataType::MdRating => "MD_RATING",
        MetaDataType::MdDate => "MD_DATE",
        MetaDataType::MdTime => "MD_TIME",
    }
}

fn list_type(name: &str) -> MetaDataListType {
    if name == "game" {
        GameMetadata
    } else {
        FolderMetadata
    }
}

/// The same home on both sides (MD_PATH values use `~/`).
const HOME: &str = "/es-reference-home";

fn start() -> Option<Harness> {
    let mut es = Harness::start()?;
    es.ok("fs.sethome", &[HOME]);
    fsu::set_home_path(HOME);
    Some(es)
}

// MetaData ------------------------------------------------------------------------

fn random_metadata_xml(rng: &mut StdRng, tag: &str) -> String {
    let keys = [
        "name",
        "sortname",
        "desc",
        "image",
        "video",
        "marquee",
        "thumbnail",
        "rating",
        "releasedate",
        "developer",
        "publisher",
        "genre",
        "players",
        "favorite",
        "hidden",
        "kidgame",
        "playcount",
        "lastplayed",
        "path",
        "unknown",
    ];
    let values = [
        "",
        "x",
        "Super Game",
        "0.5",
        "1",
        "0",
        "-3",
        "12abc",
        "3.75e1",
        "true",
        "false",
        "19850913T000000",
        "not-a-date-time",
        "./images/a.png",
        "~/media/b.png",
        "/abs/c.png",
        "rel/d.png",
        "../e.png",
        "a &amp; b",
        "  spaced  ",
        "line\nbreak",
        "é€",
        "&lt;tag&gt;",
    ];
    let mut out = format!("<{tag}>");
    for _ in 0..rng.random_range(0..10) {
        let k = keys.choose(rng).unwrap();
        let v = values.choose(rng).unwrap();
        if rng.random_bool(0.1) {
            out += &format!("<{k}/>");
        } else {
            out += &format!("<{k}>{v}</{k}>");
        }
    }
    out += &format!("</{tag}>");
    out
}

#[test]
fn meta_data() {
    let Some(mut es) = start() else {
        return;
    };
    let mut diff = Diff::new("MetaData");
    let mut rng = rng();

    for tag in ["game", "folder"] {
        let ours: Vec<String> = meta_data::get_mdd_by_type(list_type(tag))
            .iter()
            .map(|d| {
                format!(
                    "{}|{}|{}|{}|{}|{}",
                    d.key,
                    md_type_name(d.r#type),
                    d.default_value,
                    fmt_b(d.is_statistic),
                    d.display_name,
                    d.display_prompt
                )
            })
            .collect();
        diff.eq(
            format!("getMDDByType({tag})"),
            es.ok("md.decls", &[tag]),
            ours,
        );
    }

    let relative_to = ["/roms/nes", "/roms/nes/", "/es-reference-home/roms", ""];
    for _ in 0..iterations(800) {
        let tag = *["game", "folder"].choose(&mut rng).unwrap();
        let xml = random_metadata_xml(&mut rng, tag);
        let rel = *relative_to.choose(&mut rng).unwrap();
        let ignore = rng.random_bool(0.5);
        let theirs = match es.call("md.roundtrip", &[tag, &xml, rel, &fmt_b(ignore)]) {
            es_reference::Response::Ok(v) => v
                .iter()
                .map(|f| String::from_utf8_lossy(f).into_owned())
                .collect::<Vec<_>>(),
            es_reference::Response::Exception(e) => {
                // an empty MD_PATH value made relative to "": ES's
                // removeCommonPath throws (documented deviation)
                assert!(rel.is_empty(), "ES threw on {xml}: {e}");
                diff.record_deviation(
                    "core-utils ES bugs fixed: removeCommonPath(p, p) throws",
                    format!("appendToXML({xml:?}, relativeTo \"\"): ES throws {e}"),
                );
                continue;
            }
        };

        // the harness: load_buffer, then first_child()
        let mut doc = XmlDocument::new();
        assert!(doc.load_buffer(xml.as_bytes()).ok(), "{xml}");
        let md = MetaDataList::create_from_xml(list_type(tag), doc.first_child().unwrap(), rel);
        let mut out = Document::new();
        let mut parent = Element::new(tag);
        md.append_to_xml(&mut parent, ignore, rel);
        out.append_node(Node::Element(parent));
        let mut ours = vec![out.save(), fmt_b(md.was_changed())];
        ours.extend(
            md.get_mdd()
                .iter()
                .map(|d| format!("{}={}", d.key, md.get(d.key))),
        );
        // Batocera (D3): folders keep the game keys ES declares for games
        // only; without them, the output must be ES's
        let deviation = tag == "folder" && {
            let mut es_view = md.clone();
            for key in ["favorite", "hidden", "kidgame", "playcount", "lastplayed"] {
                es_view.set(key, "");
            }
            let mut out = Document::new();
            let mut parent = Element::new(tag);
            es_view.append_to_xml(&mut parent, ignore, rel);
            out.append_node(Node::Element(parent));
            theirs.first() == Some(&out.save()) && theirs[1..] == ours[1..]
        };
        diff.eq_or_deviation(
            format!("createFromXML/appendToXML({tag}, {xml:?}, {rel:?}, {ignore})"),
            theirs,
            ours,
            deviation,
            "app-data: Batocera's extended metadata: folders keep the game keys",
        );
    }

    // getInt (atoi) / getFloat (atof) on odd values
    let numbers = [
        "",
        "0",
        "12",
        "-7",
        "+3",
        " 42",
        "42 ",
        "3.9",
        "1e3",
        "0x1F",
        "abc",
        "12abc",
        "2147483647",
        "2147483648",
        "-2147483649",
        "99999999999",
        ".5",
        "-.5e-2",
        "inf",
        "nan",
        "1,5",
        "\t7",
    ];
    for n in numbers {
        let mut md = MetaDataList::new(GameMetadata);
        md.set("rating", n);
        md.set("playcount", n);
        // ES's atoi is `(int)strtol`: out of the int range, the result
        // depends on sizeof(long) (the x86-64 harness wraps, ES on a 32-bit
        // ARM saturates like the port built for it)
        let out_of_range = n
            .trim_start()
            .parse::<i64>()
            .is_ok_and(|v| i32::try_from(v).is_err());
        diff.eq_or_deviation(
            format!("getInt({n:?})"),
            es.ok1("md.getint", &["game", "playcount", n]),
            md.get_int("playcount").to_string(),
            out_of_range && cfg!(target_pointer_width = "32"),
            "es-reference: atoi overflow depends on sizeof(long) (x86-64 harness, 32-bit target)",
        );
        diff.eq(
            format!("getFloat({n:?})"),
            es.ok1("md.getfloat", &["game", "rating", n]),
            fmt_f(md.get_float("rating")),
        );
    }

    diff.finish();
}

// PlatformIds ----------------------------------------------------------------------

#[test]
fn platform_ids() {
    let Some(mut es) = start() else {
        return;
    };
    let mut diff = Diff::new("PlatformIds");
    let count: u32 = es.ok1("platform.count", &[]).parse().unwrap();
    diff.eq("PLATFORM_COUNT", count, PlatformId::PlatformCount as u32);
    for i in 0..=count {
        let name = es.ok1("platform.name", &[&i.to_string()]);
        let id = platform_id::get_platform_id(&name);
        diff.eq(
            format!("getPlatformId({name:?})"),
            es.ok1("platform.id", &[&name]),
            (id as u32).to_string(),
        );
        diff.eq(
            format!("getPlatformName({i})"),
            name.clone(),
            platform_id::get_platform_name(platform_from_index(i)).to_owned(),
        );
    }
    for name in [
        "", "NES", "nes ", "unknown", "invalid", "ignore", "arcade", "3do", "pc",
    ] {
        diff.eq(
            format!("getPlatformId({name:?})"),
            es.ok1("platform.id", &[name]),
            (platform_id::get_platform_id(name) as u32).to_string(),
        );
    }
    diff.finish();
}

/// The `PlatformId` numbered `i` (found through its name).
fn platform_from_index(i: u32) -> PlatformId {
    if i == PlatformId::PlatformCount as u32 {
        return PlatformId::PlatformCount;
    }
    (0..PlatformId::PlatformCount as u32)
        .map(|j| platform_id::get_platform_id(platform_id::get_platform_name(index_to_id(j))))
        .find(|id| *id as u32 == i)
        .unwrap_or(PlatformId::PlatformUnknown)
}

fn index_to_id(i: u32) -> PlatformId {
    // SAFETY: `PlatformId` is `repr(u32)` with contiguous values from 0 to
    // `PlatformCount`, and `i` is below `PlatformCount`.
    unsafe { std::mem::transmute::<u32, PlatformId>(i) }
}

// InputConfig -----------------------------------------------------------------------

const INPUT_TYPES: &[&str] = &["axis", "button", "hat", "key", "cec-button", "bogus", ""];
const INPUT_NAMES: &[&str] = &[
    "a",
    "b",
    "up",
    "down",
    "left",
    "right",
    "start",
    "select",
    "UP",
    "LeftAnalogUp",
    "leftanalogdown",
    "hotkeyenable",
    "pageup",
    "x",
    "",
];

fn random_input_config(rng: &mut StdRng) -> String {
    let mut out = String::from("<inputConfig type=\"joystick\" deviceName=\"Pad\">");
    for _ in 0..rng.random_range(0..8) {
        let name = INPUT_NAMES.choose(rng).unwrap();
        let t = INPUT_TYPES.choose(rng).unwrap();
        let id = ["0", "1", "13", "-1", "1073741906", "x", ""]
            .choose(rng)
            .unwrap();
        let value = ["1", "-1", "0", "4", "8", "abc", ""].choose(rng).unwrap();
        out += &format!("<input name=\"{name}\" type=\"{t}\" id=\"{id}\" value=\"{value}\" />");
    }
    if rng.random_bool(0.1) {
        out += "<other/>";
    }
    out += "</inputConfig>";
    out
}

#[test]
fn input_config() {
    let Some(mut es) = start() else {
        return;
    };
    let mut diff = Diff::new("InputConfig");
    let mut rng = rng();

    for (i, t) in [
        InputType::Axis,
        InputType::Button,
        InputType::Hat,
        InputType::Key,
        InputType::CecButton,
        InputType::Count,
    ]
    .into_iter()
    .enumerate()
    {
        diff.eq(
            format!("inputTypeToString({t:?})"),
            es.ok1("input.typetostring", &[&i.to_string()]),
            input_type_to_string(t).to_owned(),
        );
    }
    for s in INPUT_TYPES {
        let t = string_to_input_type(s);
        let index = [
            InputType::Axis,
            InputType::Button,
            InputType::Hat,
            InputType::Key,
            InputType::CecButton,
            InputType::Count,
        ]
        .iter()
        .position(|x| *x == t)
        .unwrap();
        diff.eq(
            format!("stringToInputType({s:?})"),
            es.ok1("input.stringtotype", &[s]),
            index.to_string(),
        );
    }

    // Input::string()
    for _ in 0..iterations(300) {
        let device = *[-1, -2, 0, 3].choose(&mut rng).unwrap();
        let t = *INPUT_TYPES[..5].choose(&mut rng).unwrap();
        let id = *[0, 1, 13, 27, 32, 1_073_741_906, 0x41, 0x72, -1]
            .choose(&mut rng)
            .unwrap();
        let value = *[-1, 0, 1, 2, 4, 8, 3, 12].choose(&mut rng).unwrap();
        let input = Input::new(device, string_to_input_type(t), id, value, true);
        diff.eq_or_deviation(
            format!("Input({device}, {t}, {id}, {value}).string()"),
            es.ok1(
                "input.string",
                &[&device.to_string(), t, &id.to_string(), &value.to_string()],
            ),
            input.string(),
            t == "cec-button",
            "core-input: CEC key names even without libCEC (ES: Unknown)",
        );
    }

    // loadFromXML / writeToXML / lookups
    for _ in 0..iterations(400) {
        let (device, name, guid) = *[
            (-1, "Keyboard", "-1"),
            (-2, "CEC", "-2"),
            (0, "Xbox Pad", "030000005e0400008e02000014010000"),
            (1, "", ""),
        ]
        .choose(&mut rng)
        .unwrap();
        let xml = random_input_config(&mut rng);
        let mut queries: Vec<String> = Vec::new();
        for _ in 0..6 {
            let t = INPUT_TYPES[..5].choose(&mut rng).unwrap();
            let id = ["0", "1", "13", "-1"].choose(&mut rng).unwrap();
            let value = ["1", "-1", "0", "4"].choose(&mut rng).unwrap();
            let n = INPUT_NAMES[..14].choose(&mut rng).unwrap();
            queries.push(match rng.random_range(0..4) {
                0 => format!("mappedto {device} {t} {id} {value}"),
                1 => format!("mappedlike {n} {device} {t} {id} {value}"),
                2 => format!("ismappedto {n} {device} {t} {id} {value}"),
                _ => format!("byname {n}"),
            });
        }
        let mut args = vec![
            device.to_string(),
            name.to_owned(),
            guid.to_owned(),
            xml.clone(),
        ];
        args.extend(queries.iter().cloned());
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let theirs = es.ok("input.config", &args);

        let config = InputConfig::new(device, name, guid);
        let doc = Document::parse(&xml).unwrap();
        config.load_from_xml(doc.child("inputConfig").unwrap());
        let mut out = Document::new();
        let mut list = Element::new("inputList");
        config.write_to_xml(&mut list);
        out.append_node(Node::Element(list));
        let mut ours = vec![out.save(), fmt_b(config.is_configured())];
        for q in &queries {
            let w: Vec<&str> = q.split(' ').collect();
            let input = |o: usize| {
                Input::new(
                    w[o].parse().unwrap(),
                    string_to_input_type(w[o + 1]),
                    w[o + 2].parse().unwrap(),
                    w[o + 3].parse().unwrap(),
                    true,
                )
            };
            ours.push(match w[0] {
                "mappedto" => config.get_mapped_to(input(1)).join(" "),
                "mappedlike" => fmt_b(config.is_mapped_like(w[1], input(2))),
                "ismappedto" => fmt_b(config.is_mapped_to(w[1], input(2))),
                _ => match config.get_input_by_name(w[1]) {
                    Some(i) => format!(
                        "1 {} {} {} {} {}",
                        i.device,
                        input_type_to_string(i.r#type),
                        i.id,
                        i.value,
                        fmt_b(i.configured)
                    ),
                    None => "0".to_owned(),
                },
            });
        }
        diff.eq(
            format!("InputConfig({device}, {name:?}) {xml} {queries:?}"),
            theirs,
            ours,
        );
    }

    diff.finish();
}

// MameNames -------------------------------------------------------------------------

/// The texts of `<tag>` elements of a resource file.
fn resource_values(file: &str, tag: &str) -> Vec<String> {
    let path = format!("{}/resources/{file}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(path).unwrap();
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    text.split(&open)
        .skip(1)
        .filter_map(|s| s.split(&close).next())
        .map(str::to_owned)
        .collect()
}

#[test]
fn mame_names() {
    let Some(mut es) = start() else {
        return;
    };
    let mut diff = Diff::new("MameNames");
    let mut rng = rng();
    mame_names::init();

    let names = resource_values("mamenames.xml", "mamename");
    let bioses = resource_values("mamebioses.xml", "bios");
    let devices = resource_values("mamedevices.xml", "device");
    let mut corpus: Vec<String> = vec![
        String::new(),
        "unknown".to_owned(),
        "SF2".to_owned(),
        " sf2".to_owned(),
        "sf2 ".to_owned(),
    ];
    for list in [&names, &bioses, &devices] {
        for _ in 0..iterations(300) {
            corpus.push(list.choose(&mut rng).unwrap().clone());
        }
        corpus.push(list.first().unwrap().clone());
        corpus.push(list.last().unwrap().clone());
    }
    for name in &corpus {
        diff.eq(
            format!("getRealName({name:?})"),
            es.ok1("mame.realname", &[name]),
            mame_names::get_real_name(name),
        );
        diff.eq(
            format!("isBios({name:?})"),
            es.ok1("mame.isbios", &[name]),
            fmt_b(mame_names::is_bios(name)),
        );
        diff.eq(
            format!("isDevice({name:?})"),
            es.ok1("mame.isdevice", &[name]),
            fmt_b(mame_names::is_device(name)),
        );
    }
    diff.finish();
}
