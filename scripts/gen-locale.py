#!/usr/bin/env python3
"""Generates the translation catalogs from Batocera's (feature T2).

    scripts/gen-locale.py BATOCERA_ES_CHECKOUT [--report]

Batocera's EmulationStation (https://github.com/batocera-linux/
batocera-emulationstation, 703116c6a, MIT; translators' work under the
same license, see LICENSES/batocera-locale.txt) has gettext catalogs keyed
on its own English. MiSTerStation's are keyed on ES's English (its
strings), so this script:

1. extracts the messages of the sources: `tr("...")`, `tr_ctx("ctx",
   "...")`, `n_("...")`, `ngettext[_above_one]("...", "...", n)` and the
   actions of the help prompts (`("a", "select")`); writes them to
   `resources/locale/misterstation.pot`;
2. finds each message in Batocera's catalogs: same text, then same text
   with Batocera's `%s`/`%d`/`%i` placeholders as `{}`, then ignoring
   case, then through `scripts/locale-map.tsv` (an ES message Batocera
   reworded, mapped by hand to the Batocera message with the same meaning
   in the same place); a message found nowhere stays untranslated;
3. writes `resources/locale/<language>/misterstation.po` with the
   translated messages only (placeholders converted to `{}` / `{N}`),
   fuzzy translations left out.

With `--report`, lists the messages Batocera does not translate.
Deterministic: same inputs, same files.
"""
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

# Batocera's language folders and the code each is installed under (the
# LANGUAGE setting's value, short form when Batocera uses one).
LANGS = ['ar', 'ca', 'cs_CZ', 'cy_GB', 'de', 'el', 'en_GB', 'es', 'es_MX',
         'eu_ES', 'fi_FI', 'fr', 'gl_ES', 'he', 'hu', 'id_ID', 'it', 'ja_JP',
         'ko', 'nb_NO', 'nl', 'nn_NO', 'oc_FR', 'pl', 'pt_BR', 'pt_PT',
         'ro_RO', 'ru_RU', 'sk_SK', 'sv_SE', 'tr', 'uk_UA', 'vi_VN', 'zh_CN',
         'zh_TW']

BUTTONS = ('a', 'b', 'x', 'y', 'l', 'r', 'lr', 'lt', 'rt', 'start', 'select',
           'up/down', 'left/right', 'up/down/left/right', 'up', 'down',
           'left', 'right', 'joystick', 'F1')

STR = r'"((?:\\.|[^"\\])*)"'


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


def strip_tests(text):
    m = re.search(r'#\[cfg\(test\)\]\s*\n\s*mod ', text)
    return text[:m.start()] if m else text


def extract():
    """{(ctx, msgid): msgid_plural or None}, in source order."""
    msgs = {}
    for dp, _, fn in sorted(os.walk(os.path.join(ROOT, 'src'))):
        for f in sorted(fn):
            if not f.endswith('.rs') or f.endswith('tests.rs') or '/tests' in dp:
                continue
            text = strip_tests(open(os.path.join(dp, f), encoding='utf-8').read())
            text = re.sub(r'//[^\n]*', '', text)
            for m in re.finditer(r'\b(?:tr|n_)\(\s*' + STR + r'\s*\)', text):
                msgs.setdefault((None, unescape_rust(m.group(1))), None)
            for m in re.finditer(r'\btr_ctx\(\s*' + STR + r'\s*,\s*' + STR, text):
                msgs.setdefault((unescape_rust(m.group(1)), unescape_rust(m.group(2))), None)
            for m in re.finditer(r'\bngettext(?:_above_one)?\(\s*' + STR + r'\s*,\s*' + STR, text):
                msgs[(None, unescape_rust(m.group(1)))] = unescape_rust(m.group(2))
            # help prompts: (button, action)
            btn = '|'.join(re.escape(b) for b in BUTTONS)
            for m in re.finditer(r'\(\s*"(?:' + btn + r')"(?:\.(?:into|to_owned|to_string)\(\))?\s*,\s*'
                                 + STR, text):
                action = unescape_rust(m.group(1))
                if re.search(r'[a-z]{2}', action) and not action.startswith(':/') \
                        and (action not in BUTTONS or action in ('select', 'start')):
                    msgs.setdefault((None, action), None)
    return msgs


def unquote_po(s):
    return unescape_rust(s)


def parse_po(path):
    """[(ctx, msgid, msgid_plural, [msgstr...], fuzzy)] and the header."""
    entries = []
    cur = None
    field = None
    fuzzy = False
    header = ''

    def flush():
        nonlocal cur, fuzzy
        if cur is not None:
            entries.append((cur['ctx'], cur['id'], cur['plural'], cur['strs'], cur['fuzzy']))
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
        if line.startswith('#'):
            continue
        m = re.match(r'(msgctxt|msgid_plural|msgid|msgstr(?:\[(\d+)\])?)\s+"(.*)"$', line)
        if m:
            kw = m.group(1)
            val = unquote_po(m.group(3))
            if kw in ('msgctxt', 'msgid') and cur is not None and cur['strs']:
                flush()
            if cur is None:
                cur = {'ctx': None, 'id': '', 'plural': None, 'strs': [], 'fuzzy': fuzzy}
                fuzzy = False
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
                '(https://github.com/batocera-linux/batocera-emulationstation, commit\n'
                '703116c6aefb61c68f1a5ea1e725ea8bb4d6ba52, directory locale/lang/), re-keyed\n'
                'on EmulationStation\'s English by scripts/gen-locale.py. The translators\'\n'
                'work is distributed under Batocera\'s MIT license, reproduced below.\n\n'
                'Translators named by each Batocera catalog (Last-Translator and\n'
                'Language-Team), by language:\n\n')
        for lang, credits in translators:
            f.write('* %s: %s\n' % (lang, ', '.join(credits) or 'unnamed'))
        f.write('\n' + MIT)


def main():
    if len(sys.argv) < 2:
        print(__doc__)
        sys.exit(1)
    bat = sys.argv[1]
    report = '--report' in sys.argv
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
    for lang in LANGS:
        path = os.path.join(bat, 'locale', 'lang', lang, 'LC_MESSAGES', 'emulationstation2.po')
        entries, header = parse_po(path)
        exact, normed, upper = {}, {}, {}
        # Batocera's "joystick" context: the button names of the input
        # configuration (tr_ctx("joystick", ...))
        joystick = {}
        for ctx, mid, plural, strs, fuzzy in entries:
            if fuzzy or not strs or not all(strs):
                continue
            e = (mid, plural, strs)
            if ctx == 'joystick' and plural is None:
                joystick[mid.upper()] = strs[0]
            if ctx is None:
                exact.setdefault(mid, e)
                normed.setdefault(norm(mid), e)
                upper.setdefault(norm(mid).upper(), e)

        def lookup(mid):
            for key, table in ((mid, exact), (norm(mid), normed), (norm(mid).upper(), upper)):
                if key in table:
                    return table[key]
            if mid in manual:
                t = manual[mid]
                return exact.get(t) or normed.get(norm(t))
            return None

        def find(mid):
            e = lookup(mid)
            if e is not None:
                return e
            # the same message with ES's punctuation after it ("Rating: ",
            # "PLEASE WAIT..."): Batocera's translation plus that suffix
            for suffix in (': ', ':', ' :', '...', ' ...', '?', ' ?', '.'):
                stem = mid[:-len(suffix)] if mid.endswith(suffix) else None
                if stem and not placeholders(stem):
                    e = lookup(stem)
                    if e is not None and e[1] is None:
                        return (e[0], None, [e[2][0].rstrip(' .:?') + suffix])
            return None

        plural_forms = re.search(r'Plural-Forms:[^\n]*', header)
        credits = []
        for field in ('Last-Translator', 'Language-Team'):
            m = re.search(field + r': ([^\n]*)', header)
            if m:
                who = re.sub(r'\s*<[^>]*>?', '', m.group(1)).strip(' ,')
                if who and who not in credits:
                    credits.append(who)
        translators.append((lang, credits))
        lines = ['# %s translation of MiSTerStation, from Batocera EmulationStation\'s' % lang,
                 '# catalog (MIT, see LICENSES/batocera-locale.txt), re-keyed on',
                 '# EmulationStation\'s English by scripts/gen-locale.py.',
                 '# Batocera translators: %s' % (', '.join(credits) or 'unnamed'),
                 'msgid ""', 'msgstr ""',
                 '"Content-Type: text/plain; charset=UTF-8\\n"',
                 '"Language: %s\\n"' % lang]
        if plural_forms:
            lines.append('"%s\\n"' % plural_forms.group(0).replace('"', ''))
        lines.append('')
        done = 0
        missing = set()
        for (ctx, mid), plural in msgs.items():
            e = find(mid)
            if e is None:
                missing.add(mid)
                continue
            bmid, bplural, strs = e
            if plural is not None:
                if bplural is None:
                    missing.add(mid)
                    continue
                forms = [to_braces(s) for s in strs]
                if any(placeholders(f) > placeholders(mid) + placeholders(plural) for f in forms):
                    missing.add(mid)
                    continue
                if ctx is not None:
                    lines.append('msgctxt %s' % po_quote(ctx))
                if bmid != mid:
                    lines.append('#. Batocera: %s' % bmid.replace('\n', '\\n'))
                lines.append('msgid %s' % po_quote(mid))
                lines.append('msgid_plural %s' % po_quote(plural))
                for i, form in enumerate(forms):
                    lines.append('msgstr[%d] %s' % (i, po_quote(form)))
            else:
                if placeholders(mid):
                    # a template filled by locale::fmt
                    t = to_braces(strs[0])
                    ok = placeholders(t) == placeholders(mid)
                else:
                    # shown as is: Batocera's text must not be a template
                    t = strs[0]
                    ok = not PH.search(t.replace('%%', ''))
                if not ok:
                    missing.add(mid)
                    continue
                if ctx is not None:
                    lines.append('msgctxt %s' % po_quote(ctx))
                if bmid != mid:
                    lines.append('#. Batocera: %s' % bmid.replace('\n', '\\n'))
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
        stats.append((lang, done))
        missing_everywhere = missing if missing_everywhere is None else missing_everywhere & missing
    write_license(translators)
    total = len(msgs)
    for lang, done in stats:
        print(f'{lang:6} {done:5}/{total}', file=sys.stderr)
    if report:
        for (ctx, mid), _ in msgs.items():
            if mid in missing_everywhere:
                print(mid.replace('\n', '\\n'))


main()
