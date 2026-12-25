//! The launch command's placeholder expansion on raw input: a template
//! and a value (split at the first NUL byte), expanded as a game's launch
//! command (`%CONTROLLERSCONFIG%` kept, as a startup game's stored
//! command keeps it), then the result expanded again as the startup game's
//! command at boot with the value as the first pad's name.
//!
//! Invariants: no panic; a template holding no `%` comes out as written
//! and is never refused (ES runs it as is; the expansion refuses games,
//! never templates); a refused expansion is an empty command; an empty
//! template stays empty. The shell-level invariants (no value runs a
//! command, the intended arguments) are `launch_command`'s.
#![no_main]

use libfuzzer_sys::fuzz_target;
use misterstation::app::file_data::{self, Piece, PlaceholderValue};

fuzz_target!(|data: &[u8]| {
    let (template, value) = match data.iter().position(|&b| b == 0) {
        Some(at) => (&data[..at], &data[at + 1..]),
        None => (data, &[][..]),
    };
    let template = String::from_utf8_lossy(template);
    // (a file name or a pad's name holds no NUL)
    let value = String::from_utf8_lossy(value).replace('\0', "");
    let expansion = file_data::fuzz_expand_launch_command(&template, &value);
    if expansion.refused.is_some() {
        assert!(expansion.command.is_empty(), "refused but not empty");
    }
    if !template.contains('%') {
        assert!(
            expansion.refused.is_none(),
            "a template without placeholders refused"
        );
        assert_eq!(
            expansion.command, template,
            "a template without placeholders changed"
        );
    }
    if template.is_empty() {
        assert!(expansion.command.is_empty());
    }
    // the boot: the first pad's name as Batocera writes it
    let pads = PlaceholderValue::pieces(vec![Piece::literal("-p1name "), Piece::quoted(value)]);
    let boot = file_data::expand_startup_command(&expansion.command, &pads);
    if boot.refused.is_some() {
        assert!(boot.command.is_empty(), "refused at boot but not empty");
    }
});
