#!/usr/bin/env python3
"""Routes the UI strings of the sources through the translation catalog.

Wraps the string literals passed to the UI's text sinks (menu titles and
rows, message boxes, buttons, toasts...) in `tr(...)` and adds the
`use crate::core::locale::tr;` import, then lists the UI-looking literals
left alone so they can be reviewed by hand.

    scripts/wrap-tr.py [--dry-run] [--report] [files...]

Without files it walks `src/` (test files and `#[cfg(test)]` modules are
skipped). Idempotent: literals already inside `tr(`, `tr_ctx(` or
`ngettext(` are left alone.
"""
import os
import re
import sys

# Calls whose literal arguments are UI text, with the argument positions
# that are (None: every position).
SINKS = {
    # GuiSettings and its helpers
    'GuiSettings::new': None, 'GuiSettings::new_tabbed': None,
    'GuiSettings::new_with_button': {0, 1},
    'add_with_label': {0}, 'add_with_label_ex': {0}, 'add_group': {0},
    'add_sub_menu': {0}, 'add_switch': {0, 1},
    'add_option_list': {0, 1, 2}, 'add_slider': {0, 1},
    'add_with_description': {0, 1}, 'add_input_text_row': {0},
    'add_input_text_config_row': {0}, 'add_file_browser': {0},
    'add_tab': {0}, 'set_title': {0}, 'set_subtitle': {0},
    'set_close_button': {0},
    'add_setting_switch': {1}, 'add_setting_options': {1},
    'add_editable_text_component': {1}, 'add_browsable_path': {1},
    'add_override': {3, 5, 6}, 'add_features': {3},
    # components
    'MenuComponent::new': {0}, 'add_button': {0, 1},
    'OptionListComponent::new': {0}, 'TextComponent::with_text': {0},
    'ButtonComponent::new': {0, 1}, 'set_busy_text': {0},
    'GuiMsgBox::new': None, 'GuiMsgBox::new_ex': None, 'Self::new_ex': None,
    'GuiTextEditPopup::new': {0}, 'GuiTextEditPopup::new_ex': None,
    'GuiLoading::new': {0}, 'medium_text': {0},
    'display_notification_message': {0},
    # app menus' local helpers
    'entry': None, 'select': {0}, 'confirm': None, 'row_of': {0},
    'make_quit_handler': {2}, 'multi_list': {0}, 'single_list': {0, 1},
    'option_list': {0, 1}, 'named': None, 'text': None,
    'label': {0}, 'toggle_label': {0}, 'SortList::new': {0},
    'Self::build': {0},
    # MiSTer system screens
    'add_info': {1, 2, 3}, 'info': None, 'add_action': None, 'toast': {0},
    'group': {0}, 'Loaded::open': {0}, 'open': {0}, 'message': {0},
    'ask': None, 'act': {0}, 'edit_text': {0}, 'switch': None, 'busy': {0},
    'with_button': {0, 1}, 'LiveMenu::with_button': {0, 1},
    'LiveMenu::new': {0}, 'open_with': {0}, 'pick': {0},
    'update_text': {0}, 'update_title': {0}, 'value_text': {0},
    'mac_text': {1}, 'open_ip_settings': {2}, 'options': None,
    'report': None, 'new_with_icon': None, 'add': {0}, 'add_entry': {0, 1},
    'GuiGeneralScreensaverOptions::new': {0},
    'GuiVideoScreensaverOptions::new': {0},
    'GuiSlideshowScreensaverOptions::new': {0},
    'NumberList::new': {0}, 'LetterList::new': {0},
}

UPPER = re.compile(r'^[^a-z]*[A-Z]{2}[^a-z]*$')
SENTENCE = re.compile(r'^[A-Z][^{}]*\s[^{}]*[a-z]')


def is_ui(lit):
    if not re.search(r'[A-Za-z]', lit) or '{' in lit:
        return False
    return bool(UPPER.match(lit) or SENTENCE.match(lit))


def test_cut(text):
    """Where the inline test module (`#[cfg(test)] mod tests { }`, at the
    end of the file) starts; a `#[cfg(test)] mod tests;` declaration (the
    tests in their own file) cuts nothing."""
    m = re.search(r'#\[cfg\(test\)\]\s*\n\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+\w+\s*\{', text)
    return m.start() if m else len(text)


class Frame:
    def __init__(self, name, kind):
        self.name = name
        self.kind = kind
        self.arg = 0


def literals(text, limit):
    """Yields (start, end, literal, frames) for each plain string literal."""
    i = 0
    stack = []
    while i < limit:
        c = text[i]
        if text.startswith('//', i):
            j = text.find('\n', i)
            i = limit if j < 0 else j
            continue
        if text.startswith('/*', i):
            j = text.find('*/', i)
            i = limit if j < 0 else j + 2
            continue
        if c == "'":
            m = re.match(r"'(\\u\{[0-9a-fA-F]+\}|\\.|[^\\'])'", text[i:i + 14])
            i += m.end() if m else 1
            continue
        prev = text[i - 1] if i else ' '
        if c in 'rb' and not (prev.isalnum() or prev == '_'):
            m = re.match(r'(b?r(#*)|b)"', text[i:i + 6])
            if m:
                hashes = m.group(2) or ''
                if 'r' in m.group(1):
                    end = text.find('"' + hashes, i + m.end())
                    i = end + 1 + len(hashes)
                else:
                    j = i + m.end()
                    while text[j] != '"':
                        j += 2 if text[j] == '\\' else 1
                    i = j + 1
                continue
        if c == '"':
            j = i + 1
            while text[j] != '"':
                j += 2 if text[j] == '\\' else 1
            yield i, j + 1, text[i + 1:j], list(stack)
            i = j + 1
            continue
        if c in '([{':
            name = c
            if c == '(':
                m = re.search(r'((?:[A-Za-z_][A-Za-z0-9_]*(?:::<[^()]*?>)?::)?'
                              r'[A-Za-z_][A-Za-z0-9_]*!?)'
                              r'\s*(?:::<[^()]*>)?\s*$', text[max(0, i - 100):i])
                if m:
                    name = re.sub(r'::<[^()]*?>', '', m.group(1))
            stack.append(Frame(name, c))
        elif c in ')]}':
            if stack:
                stack.pop()
        elif c == ',' and stack:
            stack[-1].arg += 1
        i += 1


def sink_of(frames):
    """The sink call a literal is an argument of, or None."""
    for k in range(len(frames) - 1, -1, -1):
        f = frames[k]
        if f.kind == '{':
            return None
        if f.kind == '(' and f.name == '(':
            # a tuple: only its first element is display text
            if f.arg != 0:
                return None
            continue
        if f.kind == '[':
            continue
        if f.kind == '(':
            names = [f.name, f.name.split('::')[-1]]
            for n in names:
                if n in SINKS:
                    allowed = SINKS[n]
                    if allowed is None or f.arg in allowed:
                        return n
                    return None
            return None
    return None


def already_wrapped(text, start):
    return re.search(r'\b(tr|tr_ctx|ngettext)\(\s*$', text[max(0, start - 40):start]) is not None


def process(path, dry, report):
    text = open(path, encoding='utf-8').read()
    limit = test_cut(text)
    edits = []
    left = []
    for s, e, lit, frames in literals(text, limit):
        if not is_ui(lit) or already_wrapped(text, s):
            continue
        if sink_of(frames):
            edits.append((s, e))
        else:
            line = text.count('\n', 0, s) + 1
            name = next((f.name for f in reversed(frames) if f.kind == '(' and f.name != '('), '')
            left.append((line, name, lit))
    if report:
        for line, name, lit in left:
            print(f'{path}:{line}: [{name}] "{lit}"')
    if not edits or dry:
        return len(edits)
    out = []
    last = 0
    for s, e in edits:
        out.append(text[last:s])
        out.append('tr(' + text[s:e] + ')')
        last = e
    out.append(text[last:])
    new = ''.join(out)
    if not re.search(r'^use crate::core::locale::(tr|\{[^}]*\btr\b)', new, re.M) \
            and not re.search(r'^use (super|crate)::.*\blocale::\{?[^;]*\btr\b', new, re.M):
        m = re.search(r'^use (crate|super)::', new, re.M) or re.search(r'^use ', new, re.M)
        imp = 'use crate::core::locale::tr;\n'
        new = new[:m.start()] + imp + new[m.start():] if m else imp + new
    open(path, 'w', encoding='utf-8').write(new)
    return len(edits)


def main():
    args = [a for a in sys.argv[1:] if not a.startswith('--')]
    dry = '--dry-run' in sys.argv
    report = '--report' in sys.argv
    files = args
    if not files:
        for dp, _, fn in os.walk('src'):
            for f in fn:
                if f.endswith('.rs') and not f.endswith('tests.rs') and '/tests' not in dp \
                        and not dp.startswith('src/core/locale'):
                    files.append(os.path.join(dp, f))
    total = 0
    for p in sorted(files):
        n = process(p, dry, report)
        if n:
            print(f'{p}: {n}', file=sys.stderr)
        total += n
    print(f'{total} literals wrapped', file=sys.stderr)


main()
