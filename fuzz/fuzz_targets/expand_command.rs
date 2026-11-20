//! The launch command's placeholder expansion on raw input: a template
//! and a value (split at the first NUL byte), expanded as a game's launch
//! command, then the result expanded again as the startup game's stored
//! command with the value as the controllers' arguments.
//!
//! Invariants: no panic; a template holding no `%` comes out as written
//! (ES runs it as is); an expansion refused by the accepted grammar is
//! empty, and an empty template stays empty. The shell-level invariants
//! (no extra command, the intended arguments) are `launch_command`'s.
#![no_main]

use libfuzzer_sys::fuzz_target;
use misterstation::app::file_data;

fuzz_target!(|data: &[u8]| {
    let (template, value) = match data.iter().position(|&b| b == 0) {
        Some(at) => (&data[..at], &data[at + 1..]),
        None => (data, &[][..]),
    };
    let template = String::from_utf8_lossy(template);
    // (a file name or a pad's name holds no NUL)
    let value = String::from_utf8_lossy(value).replace('\0', "");
    let command = file_data::fuzz_expand_launch_command(&template, &value);
    if !template.contains('%') {
        assert_eq!(command, template, "a template without placeholders changed");
    }
    if template.is_empty() {
        assert!(command.is_empty());
    }
    let _ = file_data::expand_startup_command(&command, &value);
});
