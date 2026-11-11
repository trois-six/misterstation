#!/usr/bin/env python3
"""Generates the translation catalogs from Batocera's (feature T2).

    scripts/gen-locale.py BATOCERA_ES_CHECKOUT BATOCERA_ES_43_CHECKOUT [--report]

Batocera's EmulationStation (https://github.com/batocera-linux/
batocera-emulationstation, MIT; translators' work under the same license,
see LICENSES/batocera-locale.txt) has gettext catalogs keyed on its own
English. MiSTerStation's are keyed on ES's English (its strings), so this
script takes the catalogs of two checkouts: 703116c6a (the commit the port
tracks) and 2c29a330 (Batocera 43.1, whose msgids some of the port's
menus use); a checkout of another commit is an error. It:

1. extracts the messages of the sources: `tr("...")`, `tr_ctx("ctx",
   "...")`, `n_("...")`, `ngettext[_above_one]("...", "...", n)` and the
   actions of the help prompts (`("a", "select")`); writes them to
   `resources/locale/misterstation.pot`;
2. finds each message in Batocera's catalogs: same text, then same text
   with Batocera's `%s`/`%d`/`%i` placeholders as `{}`, then ignoring
   case, then through `scripts/locale-map.tsv` (an ES message Batocera
   reworded, mapped by hand to the Batocera message with the same meaning
   in the same place); a message found nowhere stays untranslated;
   both checkouts are looked in: the one whose msgid is the closest to the
   message wins (the same text, then the same ignoring case, then the
   map), 703116c6a's when both are as close (its translators' work is the
   newer; 43.1's for the messages of `PREFER_43`, screens ported from
   43.1), so a message the port words as 43.1 does takes 43.1's
   translation where 703116c6a only has a reworded msgid;
   a message with a context (`tr_ctx`) the extra file translates takes
   that translation (Batocera has no such context);
   MiSTerStation's name: a message naming MiSTerStation is found as
   Batocera's message naming EmulationStation, and every Batocera
   translation names MiSTerStation where it writes EmulationStation (in
   capitals where it writes it in capitals); a translation naming it
   another way (an abbreviation, a transliteration, "the emulator", a
   grammatical form the replacement breaks) is replaced by the extra
   entry marked `# replaces Batocera's translation`, and a message
   naming MiSTerStation whose translation does not name it is an error;
3. completes it with `scripts/locale-extra/<language>.po`, the
   hand-maintained translations of the messages Batocera lacks
   (MiSTerStation's own): Batocera's translation wins when both exist;
   the review marks (`# machine translation, to review`) stay in the
   extra file, the bundled catalog keeps no comment per message (it is
   read on the DE10-Nano);
4. writes `resources/locale/<language>/misterstation.po` with the
   translated messages only (placeholders converted to `{}` / `{N}`),
   fuzzy translations left out.

With `--report`, lists the messages Batocera does not translate, the
messages still untranslated in each language that has an extra file, and
the extra entries unused (obsolete, or translated by Batocera). With
`--missing LANG`, prints the untranslated messages of LANG as a `.po`
skeleton to fill in `scripts/locale-extra/LANG.po`. An extra entry whose
placeholders or plural forms don't match the message is an error.
Deterministic: same inputs, same files.

    scripts/gen-locale.py --features BATOCERA_LINUX_CHECKOUT OUT_DIR

writes Batocera's feature catalogs (the translations of `es_features.cfg`'s
labels, from batocera.linux's `batocera-es-system` locales, LGPL-3.0, not
bundled) as `OUT_DIR/<language>/es-features.po`, to install next to the
UI catalogs (`~/.emulationstation/resources/locale/`).
"""
import os
import re
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

# Batocera's language folders and the code each is installed under (the
# LANGUAGE setting's value, short form when Batocera uses one).
LANGS = ['ar', 'ca', 'cs_CZ', 'cy_GB', 'de', 'el', 'en_GB', 'es', 'es_MX',
         'eu_ES', 'fi_FI', 'fr', 'gl_ES', 'he', 'hu', 'id_ID', 'it', 'ja_JP',
         'ko', 'nb_NO', 'nl', 'nn_NO', 'oc_FR', 'pl', 'pt_BR', 'pt_PT',
         'ro_RO', 'ru_RU', 'sk_SK', 'sv_SE', 'tr', 'uk_UA', 'vi_VN', 'zh_CN',
         'zh_TW']

# Batocera's checkouts the catalogs come from, in the order of the
# arguments: the commit the port tracks first (its translations win), then
# Batocera 43.1, the release installed on the owner's cabinet, whose
# catalogs translate msgids the port takes from 43.1 and HEAD lacks or
# words differently.
CHECKOUTS = [('703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52', '703116c6a'),
             ('2c29a330e487210a7d51ad2650bb7b280ea44c86', '43.1')]

# The messages whose 43.1 translation wins when both checkouts translate
# the same msgid: the screens ported from Batocera 43.1 (its scraper
# screen, the view options' text filter) show what a Batocera 43.1
# installation shows (FILTRER LES JEUX PAR NOM, SCRAPER LES JEUX,
# SYSTÈMES...), compared on the owner's cabinet.
PREFER_43 = frozenset([
    'FILTER GAMES BY TEXT',
    'GAMES TO SCRAPE FOR',
    'GAMES MISSING ANY MEDIA',
    'GAMES MISSING ALL MEDIA',
    'SYSTEMS INCLUDED',
    'COMMUNITY RATING',
    'HD WHEEL',
    'MIX V1',
    'MIX V2',
    'SCREENSHOT',
    'TITLE SCREENSHOT',
    'FAN ART',
])


def check_commit(path, commit):
    """Exits when `path` is a git checkout of another commit than `commit`
    (the generated files would not be reproducible)."""
    if not os.path.isdir(os.path.join(path, 'locale', 'lang')):
        sys.exit('%s: not a Batocera EmulationStation checkout (no locale/lang)' % path)
    try:
        head = subprocess.run(['git', '-C', path, 'rev-parse', 'HEAD'], capture_output=True,
                              text=True, check=True).stdout.strip()
    except (OSError, subprocess.CalledProcessError):
        return
    if head != commit:
        sys.exit('%s: checkout of %s, expected %s' % (path, head, commit))


BUTTONS = ('a', 'b', 'x', 'y', 'l', 'r', 'lr', 'lt', 'rt', 'start', 'select',
           'up/down', 'left/right', 'up/down/left/right', 'up', 'down',
           'left', 'right', 'joystick', 'F1')

STR = r'"((?:\\[\s\S]|[^"\\])*)"'

# The hand-maintained translations of the messages Batocera lacks.
EXTRA_DIR = os.path.join(ROOT, 'scripts', 'locale-extra')

# The translator comment of an extra entry that wins over Batocera's
# translation (one naming EmulationStation another way than its name).
REPLACES = "# replaces Batocera's translation"

# EmulationStation's name as Batocera's translators write it
# (`EMULATIONSSTATION` is a misspelling of one of them).
ES_NAME = re.compile(r'EMULATIONS?STATION', re.I)


def ms_name(text):
    """`text` naming MiSTerStation where it names EmulationStation: in
    capitals where it is written in capitals."""
    return ES_NAME.sub(lambda m: 'MISTERSTATION' if m.group(0).isupper() else 'MiSTerStation',
                       text)


def es_name(mid):
    """The message as Batocera writes it: EmulationStation's name in place
    of MiSTerStation's."""
    return mid.replace('MISTERSTATION', 'EMULATIONSTATION').replace('MiSTerStation',
                                                                    'EmulationStation')


def names_ms(text):
    return 'misterstation' in text.lower()


def unescape_rust(s):
    out = []
    i = 0
    while i < len(s):
        c = s[i]
        if c != '\\':
            out.append(c)
            i += 1
            continue
        n = s[i + 1]
        if n == 'n':
            out.append('\n')
        elif n == 't':
            out.append('\t')
        elif n == 'r':
            out.append('\r')
        elif n == 'u':
            m = re.match(r'u\{([0-9a-fA-F]+)\}', s[i + 1:])
            out.append(chr(int(m.group(1), 16)))
            i += m.end() + 1
            continue
        elif n == '\n':
            # line continuation: skip the newline and the next indentation
            i += 2
            while i < len(s) and s[i] in ' \t':
                i += 1
            continue
        else:
            out.append(n)
        i += 2
    return ''.join(out)


def module_end(text, i):
    """The end of the block whose `{` is just before `i` (strings, chars
    and comments skipped)."""
    depth = 1
    while i < len(text) and depth:
        if text.startswith('//', i):
            i = text.find('\n', i)
            if i < 0:
                return len(text)
            continue
        raw = None
        if text[i] == 'r' and not (text[i - 1].isalnum() or text[i - 1] == '_'):
            raw = re.compile(r'r(#*)"').match(text, i)
        if raw:
            end = text.find('"' + raw.group(1), raw.end())
            i = len(text) if end < 0 else end + 1 + len(raw.group(1))
            continue
        c = text[i]
        if c == '"':
            m = re.compile(STR).match(text, i)
            i = m.end() if m else i + 1
            continue
        if c == "'":
            m = re.compile(r"'(?:\\.|\\u\{[0-9a-fA-F]+\}|[^'\\])'").match(text, i)
            i = m.end() if m else i + 1
            continue
        if c == '{':
            depth += 1
        elif c == '}':
            depth -= 1
        i += 1
    return i


def strip_tests(text):
    """`text` without its inline test modules (`#[cfg(test)] mod x { }`;
    a `mod tests;` file is skipped by the walk), line numbers kept."""
    out = []
    pos = 0
    pattern = r'#\[cfg\(test\)\]\s*\n\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+\w+\s*\{'
    for m in re.finditer(pattern, text):
        if m.start() < pos:
            continue
        end = module_end(text, m.end())
        out.append(text[pos:m.start()])
        out.append('\n' * text.count('\n', m.start(), end))
        pos = end
    out.append(text[pos:])
    return ''.join(out)


# (ctx, msgid) -> where the message is first used ("src/...rs:LINE"),
# filled by extract() for the `--missing` skeleton.
LOCS = {}


def extract():
    """{(ctx, msgid): msgid_plural or None}, in source order."""
    msgs = {}
    for dp, _, fn in sorted(os.walk(os.path.join(ROOT, 'src'))):
        for f in sorted(fn):
            if not f.endswith('.rs') or f.endswith('tests.rs') or '/tests' in dp:
                continue
            path = os.path.join(dp, f)
            text = strip_tests(open(path, encoding='utf-8').read())
            text = re.sub(r'//[^\n]*', '', text)
            rel = os.path.relpath(path, ROOT)

            def seen(key, m):
                LOCS.setdefault(key, '%s:%d' % (rel, text.count('\n', 0, m.start()) + 1))
                return key
            for m in re.finditer(r'\b(?:tr|n_)\(\s*' + STR + r'\s*,?\s*\)', text):
                msgs.setdefault(seen((None, unescape_rust(m.group(1))), m), None)
            for m in re.finditer(r'\btr_ctx\(\s*' + STR + r'\s*,\s*' + STR, text):
                msgs.setdefault(seen((unescape_rust(m.group(1)), unescape_rust(m.group(2))), m),
                                None)
            for m in re.finditer(r'\bngettext(?:_above_one)?\(\s*' + STR + r'\s*,\s*' + STR, text):
                msgs[seen((None, unescape_rust(m.group(1))), m)] = unescape_rust(m.group(2))
            # help prompts: (button, action)
            # (the button a literal, or the confirm / cancel button of the
            # installation: `input_config::button_ok()` / `button_back()`)
            btn = '|'.join(re.escape(b) for b in BUTTONS)
            btn = r'"(?:' + btn + r')"|(?:(?:crate::core::)?input_config::)?button_(?:ok|back)\(\)'
            for m in re.finditer(r'\(\s*(?:' + btn + r')(?:\.(?:into|to_owned|to_string)\(\))?\s*,\s*'
                                 + STR, text):
                action = unescape_rust(m.group(1))
                if re.search(r'[a-z]{2}', action) and not action.startswith(':/') \
                        and (action not in BUTTONS or action in ('select', 'start')):
                    msgs.setdefault(seen((None, action), m), None)
            # a button's help text (`add_button(name, "accept", ..)`,
            # `ButtonComponent::new(name, "discard changes", ..)`): the
            # confirm button's prompt when it is focused
            lit = r'"(?:\\[\s\S]|[^"\\])*"'
            arg = r'(?:[^,()"]|' + lit + r'|\((?:[^()"]|' + lit + r')*\))+'
            for m in re.finditer(r'\b(?:add_button|ButtonComponent::new)\(\s*' + arg + r',\s*' + STR,
                                 text):
                action = unescape_rust(m.group(1))
                if re.search(r'[a-z]{2}', action):
                    msgs.setdefault(seen((None, action), m), None)
    return msgs


def unquote_po(s):
    return unescape_rust(s)


def parse_po(path):
    """[(ctx, msgid, msgid_plural, [msgstr...], fuzzy, [comment...])] and
    the header; the comments are the translator comments (`# ...`)."""
    entries = []
    cur = None
    field = None
    fuzzy = False
    comments = []
    header = ''

    def flush():
        nonlocal cur, fuzzy
        if cur is not None:
            entries.append((cur['ctx'], cur['id'], cur['plural'], cur['strs'], cur['fuzzy'],
                            cur['comments']))
        cur = None

    for line in open(path, encoding='utf-8'):
        line = line.strip()
        if not line:
            continue
        if line.startswith('#,'):
            if cur is not None and cur['strs']:
                flush()
            fuzzy = 'fuzzy' in line
            continue
        if line == '#' or line.startswith('# '):
            if cur is not None and cur['strs']:
                flush()
            comments.append(line)
            continue
        if line.startswith('#'):
            continue
        m = re.match(r'(msgctxt|msgid_plural|msgid|msgstr(?:\[(\d+)\])?)\s+"(.*)"$', line)
        if m:
            kw = m.group(1)
            val = unquote_po(m.group(3))
            if kw in ('msgctxt', 'msgid') and cur is not None and cur['strs']:
                flush()
            if cur is None:
                cur = {'ctx': None, 'id': '', 'plural': None, 'strs': [], 'fuzzy': fuzzy,
                       'comments': comments}
                fuzzy = False
                comments = []
            if kw == 'msgctxt':
                cur['ctx'] = val
                field = 'ctx'
            elif kw == 'msgid':
                cur['id'] = val
                field = 'id'
            elif kw == 'msgid_plural':
                cur['plural'] = val
                field = 'plural'
            else:
                idx = int(m.group(2) or 0)
                while len(cur['strs']) <= idx:
                    cur['strs'].append('')
                cur['strs'][idx] = val
                field = ('str', idx)
            continue
        if line.startswith('"') and cur is not None:
            val = unquote_po(line[1:-1])
            if field == 'ctx':
                cur['ctx'] += val
            elif field == 'id':
                cur['id'] += val
            elif field == 'plural':
                cur['plural'] += val
            elif isinstance(field, tuple):
                cur['strs'][field[1]] += val
    flush()
    for e in entries:
        if e[1] == '' and e[3]:
            header = e[3][0]
    return [e for e in entries if e[1]], header


def numbered(s):
    """The placeholders of a template: (count of `{}`, sorted `{N}`)."""
    s = s.replace('{{', '').replace('}}', '')
    return len(re.findall(r'\{\}', s)), sorted(int(n) for n in re.findall(r'\{(\d+)\}', s))


def same_placeholders(english, translation):
    """Whether `translation` has every placeholder of `english`: as many
    `{}`, or the same values numbered `{0}`.. `{N-1}` (reordered)."""
    e_count, e_nums = numbered(english)
    t_count, t_nums = numbered(translation)
    if e_nums:
        return t_count == 0 and t_nums == e_nums
    return t_count + len(t_nums) == e_count and (
        not t_nums or (t_count == 0 and t_nums == list(range(e_count))))


def load_extra(lang):
    """The extra translations of `lang`: {(ctx, msgid): (plural, [msgstr],
    [comment])} and the header's nplurals, or (None, None)."""
    path = os.path.join(EXTRA_DIR, lang + '.po')
    if not os.path.exists(path):
        return None, None
    entries, header = parse_po(path)
    table = {}
    for ctx, mid, plural, strs, fuzzy, comments in entries:
        if fuzzy or not strs or not all(strs):
            continue
        if (ctx, mid) in table:
            sys.exit('%s: %r translated twice' % (path, mid))
        table[(ctx, mid)] = (plural, strs, comments)
    m = re.search(r'nplurals=(\d+)', header)
    return table, int(m.group(1)) if m else None


def check_extra(lang, mid, plural, extra, nplurals):
    """Exits on an extra translation that doesn't fit its message."""
    eplural, strs, _ = extra
    where = 'scripts/locale-extra/%s.po: %r' % (lang, mid)
    if plural is None:
        if eplural is not None or len(strs) != 1:
            sys.exit(where + ': not a plural message')
        if not same_placeholders(mid, strs[0]):
            sys.exit(where + ': placeholders differ: %r' % strs[0])
    else:
        if eplural != plural:
            sys.exit(where + ': msgid_plural should be %r' % plural)
        if nplurals is not None and len(strs) != nplurals:
            sys.exit(where + ': %d plural forms, the language has %d' % (len(strs), nplurals))
        for form in strs:
            if not same_placeholders(plural, form):
                sys.exit(where + ': placeholders differ: %r' % form)


PH = re.compile(r'%(?:(\d+)\$)?[-+ #0]*\d*(?:\.\d+)?(?:l|ll|h|z)?([sdiuxXf])')


def to_braces(s):
    """Batocera's printf placeholders as {} / {N}, `%%` as `%`, braces
    escaped."""
    s = s.replace('{', '{{').replace('}', '}}')
    out = []
    i = 0
    for m in re.finditer(r'%%|' + PH.pattern, s):
        out.append(s[i:m.start()])
        if m.group(0) == '%%':
            out.append('%')
        elif m.group(1):
            out.append('{%d}' % (int(m.group(1)) - 1))
        else:
            out.append('{}')
        i = m.end()
    out.append(s[i:])
    return ''.join(out)


def norm(s):
    return to_braces(s).replace('{{', '{').replace('}}', '}').strip()


def load_map():
    m = {}
    path = os.path.join(ROOT, 'scripts', 'locale-map.tsv')
    if os.path.exists(path):
        for line in open(path, encoding='utf-8'):
            line = line.rstrip('\n')
            if not line or line.startswith('#'):
                continue
            ours, theirs = line.split('\t')
            m[ours.replace('\\n', '\n')] = theirs.replace('\\n', '\n')
    return m


def po_quote(s):
    s = s.replace('\\', '\\\\').replace('"', '\\"').replace('\t', '\\t')
    if '\n' in s.rstrip('\n') or len(s) > 70:
        parts = s.split('\n')
        lines = [p + '\\n' for p in parts[:-1]] + ([parts[-1]] if parts[-1] else [])
        return '""\n' + '\n'.join('"%s"' % p for p in lines)
    return '"%s"' % s.replace('\n', '\\n')


def placeholders(s):
    return len(re.findall(r'\{\d*\}', s.replace('{{', '').replace('}}', '')))


MIT = """Copyright (c) 2014 Alec Lofquist
Copyright (c) the Batocera EmulationStation contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
"""


def write_license(translators):
    path = os.path.join(ROOT, 'LICENSES', 'batocera-locale.txt')
    with open(path, 'w', encoding='utf-8') as f:
        f.write('Translations reused from Batocera EmulationStation\n'
                '==================================================\n\n'
                'The translations in resources/locale/<language>/misterstation.po come\n'
                'from the gettext catalogs of Batocera\'s EmulationStation fork\n'
                '(https://github.com/batocera-linux/batocera-emulationstation, commits\n'
                '703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52 and\n'
                '2c29a330e487210a7d51ad2650bb7b280ea44c86 (Batocera 43.1), directory\n'
                'locale/lang/), re-keyed on EmulationStation\'s English by\n'
                'scripts/gen-locale.py. The translators\' work is distributed under\n'
                'Batocera\'s MIT license, reproduced below.\n\n'
                'Translators named by each Batocera catalog (Last-Translator and\n'
                'Language-Team), by language:\n\n')
        for lang, credits in translators:
            f.write('* %s: %s\n' % (lang, ', '.join(credits) or 'unnamed'))
        f.write('\n' + MIT)


def batocera_fits(e, mid, plural):
    """Whether Batocera's entry `e` can translate `mid`: a plural for a
    plural message, the same placeholders for a template, no placeholder
    for a text shown as is."""
    bmid, bplural, strs = e
    if plural is not None:
        if bplural is None:
            return False
        forms = [to_braces(s) for s in strs]
        return not any(placeholders(f) > placeholders(mid) + placeholders(plural) for f in forms)
    if placeholders(mid):
        # a template filled by locale::fmt
        return placeholders(to_braces(strs[0])) == placeholders(mid)
    # shown as is: Batocera's text must not be a template
    return not PH.search(strs[0].replace('%%', ''))


def load_batocera(checkout, lang):
    """Batocera's catalog of `lang` in `checkout`, as lookup tables: msgid
    -> (msgid, msgid_plural, [msgstr]) exact, with `{}` placeholders,
    uppercased; the "joystick" context (the button names of the input
    configuration, tr_ctx("joystick", ...)); the header."""
    path = os.path.join(checkout, 'locale', 'lang', lang, 'LC_MESSAGES', 'emulationstation2.po')
    entries, header = parse_po(path)
    exact, normed, upper, joystick = {}, {}, {}, {}
    for ctx, mid, plural, strs, fuzzy, _ in entries:
        if fuzzy or not strs or not all(strs):
            continue
        e = (mid, plural, strs)
        if ctx == 'joystick' and plural is None:
            joystick[mid.upper()] = strs[0]
        if ctx is None:
            exact.setdefault(mid, e)
            normed.setdefault(norm(mid), e)
            upper.setdefault(norm(mid).upper(), e)
    return {'exact': exact, 'normed': normed, 'upper': upper, 'joystick': joystick,
            'header': header}


def find_in(src, mid, manual):
    """Batocera's entry translating `mid` in one catalog (`load_batocera`)
    and how close its msgid is: 0 the same text (placeholders aside), 1 the
    same ignoring case, 2 through `locale-map.tsv`, 3 the stem of a message
    ending with punctuation; (None, None) when none does."""
    def lookup_key(mid):
        for rank, key, table in ((0, mid, src['exact']), (0, norm(mid), src['normed']),
                                 (1, norm(mid).upper(), src['upper'])):
            if key in table:
                return table[key], rank
        if mid in manual:
            t = manual[mid]
            e = src['exact'].get(t) or src['normed'].get(norm(t))
            if e is not None:
                return e, 2
        return None, None

    def lookup(mid):
        # Batocera's message names EmulationStation where ours names
        # MiSTerStation; its translations name MiSTerStation
        e, rank = lookup_key(mid)
        if e is None and es_name(mid) != mid:
            e, rank = lookup_key(es_name(mid))
        return (e and (e[0], e[1], [ms_name(s) for s in e[2]])), rank

    e, rank = lookup(mid)
    if e is not None:
        return e, rank
    # the same message with ES's punctuation after it ("Rating: ",
    # "PLEASE WAIT..."): Batocera's translation plus that suffix
    for suffix in (': ', ':', ' :', '...', ' ...', '?', ' ?', '.'):
        stem = mid[:-len(suffix)] if mid.endswith(suffix) else None
        if stem and not placeholders(stem):
            e, _ = lookup(stem)
            if e is not None and e[1] is None:
                return (e[0], None, [e[2][0].rstrip(' .:?') + suffix]), 3
    return None, None


def missing_skeleton(lang, plural_forms, nplurals, msgs, missing, used_extra):
    """The untranslated messages of `lang` as a `.po` skeleton."""
    out = ['# Messages of %s with no translation yet: translate them in' % lang,
           '# scripts/locale-extra/%s.po.' % lang,
           'msgid ""', 'msgstr ""', '"Content-Type: text/plain; charset=UTF-8\\n"',
           '"Language: %s\\n"' % lang]
    if plural_forms:
        out.append('"%s\\n"' % plural_forms.group(0).replace('"', ''))
    out.append('')
    for (ctx, mid), plural in msgs.items():
        if (ctx, mid) not in missing or (ctx, mid) in used_extra:
            continue
        out.append('#: %s' % LOCS.get((ctx, mid), '?'))
        if ctx is not None:
            out.append('msgctxt %s' % po_quote(ctx))
        out.append('msgid %s' % po_quote(mid))
        if plural is None:
            out.append('msgstr ""')
        else:
            out.append('msgid_plural %s' % po_quote(plural))
            for i in range(nplurals or 2):
                out.append('msgstr[%d] ""' % i)
        out.append('')
    return '\n'.join(out)


FEATURES_LOCALES = os.path.join('package', 'batocera', 'emulationstation', 'batocera-es-system',
                                'locales')


def write_features(checkout, out_dir):
    """Batocera's feature catalogs (the translations of es_features.cfg's
    labels, msgctxt `game_options`) from a batocera.linux checkout, as
    `<out_dir>/<language>/es-features.po` for `locale::tr_game_option`:
    translated, non-fuzzy entries only, no comments. Not bundled:
    batocera.linux is LGPL-3.0."""
    src = os.path.join(checkout, FEATURES_LOCALES)
    for lang in sorted(os.listdir(src)):
        path = os.path.join(src, lang, 'batocera-es-system.po')
        if not os.path.isfile(path):
            continue
        entries, header = parse_po(path)
        out = ['# Batocera\'s feature translations (batocera.linux, LGPL-3.0:',
               '# package/batocera/emulationstation/batocera-es-system/locales/%s),' % lang,
               '# extracted by scripts/gen-locale.py --features.',
               'msgid ""', 'msgstr %s' % po_quote(header), '']
        count = 0
        for ctx, mid, plural, strs, fuzzy, _ in entries:
            if ctx != 'game_options' or fuzzy or plural is not None or not strs or not strs[0]:
                continue
            out += ['msgctxt %s' % po_quote(ctx), 'msgid %s' % po_quote(mid),
                    'msgstr %s' % po_quote(strs[0]), '']
            count += 1
        os.makedirs(os.path.join(out_dir, lang), exist_ok=True)
        with open(os.path.join(out_dir, lang, 'es-features.po'), 'w', encoding='utf-8') as f:
            f.write('\n'.join(out))
        print('%s: %d feature translations' % (lang, count))


def main():
    if len(sys.argv) < 2:
        print(__doc__)
        sys.exit(1)
    if sys.argv[1] == '--features':
        if len(sys.argv) != 4:
            print(__doc__)
            sys.exit(1)
        write_features(sys.argv[2], sys.argv[3])
        return
    report = '--report' in sys.argv
    missing_lang = sys.argv[sys.argv.index('--missing') + 1] if '--missing' in sys.argv else None
    paths = [a for i, a in enumerate(sys.argv[1:], 1)
             if not a.startswith('--') and sys.argv[i - 1] != '--missing']
    if len(paths) != len(CHECKOUTS):
        print(__doc__)
        sys.exit(1)
    checkouts = []
    for path, (commit, label) in zip(paths, CHECKOUTS):
        check_commit(path, commit)
        checkouts.append((path, label))
    msgs = extract()
    manual = load_map()

    # template
    out_dir = os.path.join(ROOT, 'resources', 'locale')
    os.makedirs(out_dir, exist_ok=True)
    with open(os.path.join(out_dir, 'misterstation.pot'), 'w', encoding='utf-8') as f:
        f.write('# MiSTerStation UI messages, keyed on EmulationStation\'s English.\n'
                '# Generated by scripts/gen-locale.py.\n'
                'msgid ""\nmsgstr ""\n"Content-Type: text/plain; charset=UTF-8\\n"\n\n')
        for (ctx, mid), plural in msgs.items():
            if ctx is not None:
                f.write('msgctxt %s\n' % po_quote(ctx))
            f.write('msgid %s\n' % po_quote(mid))
            if plural is not None:
                f.write('msgid_plural %s\nmsgstr[0] ""\nmsgstr[1] ""\n\n' % po_quote(plural))
            else:
                f.write('msgstr ""\n\n')

    missing_everywhere = None
    stats = []
    translators = []
    unused_extra = []
    left = []
    for lang in LANGS:
        extra, extra_nplurals = load_extra(lang)
        sources = [load_batocera(checkout, lang) for checkout, _ in checkouts]
        # the button names of the input configuration: HEAD's, then 43.1's
        joystick = {}
        for src in sources:
            for k, v in src['joystick'].items():
                joystick.setdefault(k, v)

        def find(mid, plural):
            """The Batocera entry translating `mid` and its source (0: HEAD,
            1: 43.1), or (None, None): the closest msgid wins (`rank`),
            HEAD's when both match as closely (43.1's for `PREFER_43`)."""
            found = []
            for i, src in enumerate(sources):
                e, rank = find_in(src, mid, manual)
                if e is not None and batocera_fits(e, mid, plural):
                    found.append((rank, i, e))
            if not found:
                return None, None
            # HEAD's when both match as closely, 43.1's for PREFER_43
            prefer_43 = mid in PREFER_43
            rank, i, e = min(found, key=lambda f: (f[0], -f[1] if prefer_43 else f[1]))
            return e, i

        plural_forms = None
        for src in sources:
            plural_forms = plural_forms or re.search(r'Plural-Forms:[^\n]*', src['header'])
        nplurals = plural_forms and re.search(r'nplurals=(\d+)', plural_forms.group(0))
        nplurals = int(nplurals.group(1)) if nplurals else extra_nplurals
        credits = []
        for src in sources:
            for field in ('Last-Translator', 'Language-Team'):
                m = re.search(field + r': ([^\n]*)', src['header'])
                if m:
                    who = re.sub(r'\s*<[^>]*>?', '', m.group(1)).strip(' ,')
                    if who and who not in credits:
                        credits.append(who)
        translators.append((lang, credits))
        lines = ['# %s translation of MiSTerStation, from Batocera EmulationStation\'s' % lang,
                 '# catalog (MIT, see LICENSES/batocera-locale.txt), re-keyed on',
                 '# EmulationStation\'s English by scripts/gen-locale.py.',
                 '# Batocera translators: %s' % (', '.join(credits) or 'unnamed'),
                 ] + ([
                     '# Completed with scripts/locale-extra/%s.po (messages Batocera' % lang,
                     '# does not translate, and Batocera\'s naming EmulationStation another',
                     '# way, renamed), which marks the translations not reviewed yet.',
                 ] if extra else []) + [
                 'msgid ""', 'msgstr ""',
                 '"Content-Type: text/plain; charset=UTF-8\\n"',
                 '"Language: %s\\n"' % lang]
        if plural_forms:
            lines.append('"%s\\n"' % plural_forms.group(0).replace('"', ''))
        lines.append('')
        done = 0
        missing = set()
        used_extra = set()
        by_source = [0] * len(sources)
        for (ctx, mid), plural in msgs.items():
            # a message with a context (a word Batocera uses with another
            # meaning) takes the extra translation of that context first
            x = extra.get((ctx, mid)) if extra else None
            own = x is not None and (ctx is not None or REPLACES in x[2])
            e, source = (None, None) if own else find(mid, plural)
            if e is not None and names_ms(mid) and not all(names_ms(s) for s in e[2]):
                sys.exit('%s: Batocera\'s translation of %r does not name MiSTerStation: %r; '
                         'replace it in scripts/locale-extra/%s.po (%s)'
                         % (lang, mid, e[2], lang, REPLACES))
            if e is None:
                missing.add((ctx, mid))
                x = extra.get((ctx, mid)) if extra else None
                if x is None:
                    continue
                check_extra(lang, mid, plural, x, nplurals)
                if names_ms(mid) and not all(names_ms(s) for s in x[1]):
                    sys.exit('scripts/locale-extra/%s.po: %r: the translation does not name '
                             'MiSTerStation' % (lang, mid))
                used_extra.add((ctx, mid))
                if ctx is not None:
                    lines.append('msgctxt %s' % po_quote(ctx))
                lines.append('msgid %s' % po_quote(mid))
                if plural is None:
                    lines.append('msgstr %s' % po_quote(x[1][0]))
                else:
                    lines.append('msgid_plural %s' % po_quote(plural))
                    for i, form in enumerate(x[1]):
                        lines.append('msgstr[%d] %s' % (i, po_quote(form)))
                lines.append('')
                done += 1
                continue
            bmid, bplural, strs = e
            by_source[source] += 1
            batocera_label = 'Batocera' if source == 0 else 'Batocera ' + checkouts[source][1]
            if plural is not None:
                forms = [to_braces(s) for s in strs]
                if ctx is not None:
                    lines.append('msgctxt %s' % po_quote(ctx))
                if bmid != mid:
                    lines.append('#. %s: %s' % (batocera_label, bmid.replace('\n', '\\n')))
                lines.append('msgid %s' % po_quote(mid))
                lines.append('msgid_plural %s' % po_quote(plural))
                for i, form in enumerate(forms):
                    lines.append('msgstr[%d] %s' % (i, po_quote(form)))
            else:
                t = to_braces(strs[0]) if placeholders(mid) else strs[0]
                if ctx is not None:
                    lines.append('msgctxt %s' % po_quote(ctx))
                if bmid != mid:
                    lines.append('#. %s: %s' % (batocera_label, bmid.replace('\n', '\\n')))
                lines.append('msgid %s' % po_quote(mid))
                lines.append('msgstr %s' % po_quote(t))
            lines.append('')
            done += 1
        for (ctx, mid), plural in msgs.items():
            if ctx is None and plural is None and mid.upper() in joystick \
                    and not PH.search(joystick[mid.upper()]):
                lines.append('msgctxt "joystick"')
                lines.append('msgid %s' % po_quote(mid))
                lines.append('msgstr %s' % po_quote(joystick[mid.upper()]))
                lines.append('')
        lang_dir = os.path.join(out_dir, lang)
        os.makedirs(lang_dir, exist_ok=True)
        with open(os.path.join(lang_dir, 'misterstation.po'), 'w', encoding='utf-8') as f:
            f.write('\n'.join(lines))
        stats.append((lang, done, by_source))
        if extra is not None:
            unused_extra.extend((lang, k) for k in extra if k not in used_extra)
            left.append((lang, [k for k in msgs if k in missing and k not in used_extra]))
        if lang == missing_lang:
            print(missing_skeleton(lang, plural_forms, nplurals, msgs, missing, used_extra))
        missing_everywhere = missing if missing_everywhere is None else missing_everywhere & missing
    write_license(translators)
    total = len(msgs)
    for lang, done, by_source in stats:
        print(f'{lang:6} {done:5}/{total} (Batocera: ' + ', '.join(
            f'{label} {n}' for (_, label), n in zip(checkouts, by_source)) + ')', file=sys.stderr)
    if report:
        print('# Not translated by Batocera in any language:')
        for (ctx, mid), _ in msgs.items():
            if (ctx, mid) in missing_everywhere:
                print(mid.replace('\n', '\\n'))
        for lang, keys in left:
            print('# %s: %d left untranslated' % (lang, len(keys)))
            for ctx, mid in keys:
                print(mid.replace('\n', '\\n'))
        for lang, (ctx, mid) in unused_extra:
            print('# %s: unused extra entry (obsolete or translated by Batocera): %s'
                  % (lang, mid.replace('\n', '\\n')))


main()
