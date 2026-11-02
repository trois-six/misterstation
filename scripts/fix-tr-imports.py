#!/usr/bin/env python3
"""Moves a `use crate::core::locale::...;` line that `wrap-tr.py` put at the
top of the std imports into the crate imports (the repository's import
groups: std, external crates, then `crate::`/`super::`)."""
import os
import re

for dp, _, fn in os.walk('src'):
    for f in fn:
        if not f.endswith('.rs'):
            continue
        p = os.path.join(dp, f)
        lines = open(p, encoding='utf-8').read().split('\n')
        idx = next((i for i, l in enumerate(lines)
                    if re.match(r'use crate::core::locale::', l)), None)
        if idx is None or idx + 1 >= len(lines):
            continue
        if not re.match(r'use (std|core|alloc)::|use [a-z_0-9]+::', lines[idx + 1]) \
                or lines[idx + 1].startswith(('use crate::', 'use super::', 'use self::')):
            continue
        line = lines.pop(idx)
        target = next((i for i, l in enumerate(lines)
                       if l.startswith(('use crate::', 'use super::'))), None)
        if target is None:
            # after the last top-level use
            last = max(i for i, l in enumerate(lines) if l.startswith('use '))
            while not lines[last].rstrip().endswith(';'):
                last += 1
            lines.insert(last + 1, '')
            lines.insert(last + 2, line)
        else:
            lines.insert(target, line)
        open(p, 'w', encoding='utf-8').write('\n'.join(lines))
        print(p)
