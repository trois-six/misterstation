//! Port of `es-app/src/ScraperCmdLine.{h,cpp}`: the interactive terminal
//! scraper of `--scrape`.
//!
//! In ES the scraping itself is commented out (it targets a scraper API
//! that no longer exists): the command asks its questions, then prints
//! "ACTUALLY THIS IS STILL TODO". The same happens here.
//!
//! `std::cin` / `std::cout` are any [`BufRead`] / [`Write`] (see
//! [`run_scraper_cmdline_io`]); [`Cin`] reproduces the `std::istream`
//! state rules ES's reads depend on (a failed read makes every later read
//! fail, `getline` then leaves its string untouched).

use std::io::{BufRead, Write};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

use crate::app::system_data::{self, SystemData, SystemDataRef};

/// `SIGINT` was received: the reading thread quits at its next read.
static INTERRUPTED: AtomicBool = AtomicBool::new(false);
/// The thread reading the terminal (its kernel thread id), 0 before the
/// handler is installed.
static READER_TID: AtomicI64 = AtomicI64::new(0);

/// The calling thread's kernel id (`gettid`, async-signal-safe).
fn thread_id() -> i64 {
    // SAFETY: gettid takes no argument and cannot fail.
    i64::from(unsafe { libc::syscall(libc::SYS_gettid) } as i32)
}

/// `void handle_interrupt_signal(int)`, installed for `SIGINT`.
///
/// ES bug fixed: ES logs, deletes the systems (saving their gamelists)
/// and exits from the handler itself, none of which may run in a signal
/// handler (the allocator, the log's lock, a thread's own system vector
/// when the signal lands on another thread). The handler only records the
/// signal, and makes sure it reaches the reading thread, whose read then
/// fails with `EINTR` (the handler is installed without `SA_RESTART`):
/// that thread does ES's work ([`quit_if_interrupted`]).
extern "C" fn handle_interrupt_signal(_p: libc::c_int) {
    INTERRUPTED.store(true, Ordering::SeqCst);
    let reader = READER_TID.load(Ordering::SeqCst);
    if reader != 0 && reader != thread_id() {
        // SAFETY: tgkill(2) with this process' id and one of its threads;
        // a plain system call, async-signal-safe.
        unsafe {
            libc::syscall(
                libc::SYS_tgkill,
                libc::getpid(),
                reader as libc::pid_t,
                libc::SIGINT,
            );
        }
    }
}

/// What ES's handler does, on the reading thread once a read was
/// interrupted: log, delete the systems (their gamelists saved), exit.
fn quit_if_interrupted() {
    if !INTERRUPTED.load(Ordering::SeqCst) {
        return;
    }
    // ES bug fixed: ES calls `sleep(50)` here, and unistd's sleep() takes
    // seconds: Ctrl+C hung for 50 s before quitting. It quits at once.

    log::info!("Interrupt received during scrape...");

    SystemData::delete_systems();

    std::process::exit(1);
}

/// `signal(SIGINT, handle_interrupt_signal)`, without `SA_RESTART` (see
/// [`handle_interrupt_signal`]); the calling thread is the one reading.
fn install_interrupt_handler() {
    READER_TID.store(thread_id(), Ordering::SeqCst);
    // SAFETY: a zeroed sigaction is valid; the handler only touches
    // atomics and makes a system call.
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = handle_interrupt_signal as extern "C" fn(libc::c_int) as usize;
        libc::sigemptyset(&mut action.sa_mask);
        action.sa_flags = 0;
        libc::sigaction(libc::SIGINT, &action, std::ptr::null_mut());
    }
}

/// The `std::istream` reads of ES's `std::cin`.
pub struct Cin<R: BufRead> {
    input: R,
    fail: bool,
    eof: bool,
}

impl<R: BufRead> Cin<R> {
    pub fn new(input: R) -> Self {
        Self {
            input,
            fail: false,
            eof: false,
        }
    }

    fn good(&self) -> bool {
        !self.fail && !self.eof
    }

    fn peek(&mut self) -> Option<u8> {
        loop {
            quit_if_interrupted();
            match self.input.fill_buf() {
                Ok(buf) => return buf.first().copied(),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => return None,
            }
        }
    }

    fn bump(&mut self) {
        self.input.consume(1);
    }

    /// `operator>>(int&)`: skips white space, reads `[+-]?[0-9]+`. Without
    /// digits the value is 0 and the stream fails; out of range values are
    /// clamped and fail; a stream already failed leaves `value` untouched.
    pub fn read_int(&mut self, value: &mut i32) {
        // sentry: skip white space
        if !self.good() {
            self.fail = true;
            return;
        }
        loop {
            match self.peek() {
                Some(b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r') => self.bump(),
                Some(_) => break,
                None => {
                    self.eof = true;
                    self.fail = true;
                    return;
                }
            }
        }

        // num_get
        let mut negative = false;
        if let Some(c @ (b'+' | b'-')) = self.peek() {
            negative = c == b'-';
            self.bump();
        }
        let mut digits = 0;
        let mut magnitude: i64 = 0;
        loop {
            match self.peek() {
                Some(c) if c.is_ascii_digit() => {
                    magnitude = (magnitude * 10 + i64::from(c - b'0')).min(i64::from(u32::MAX) + 1);
                    digits += 1;
                    self.bump();
                }
                Some(_) => break,
                None => {
                    self.eof = true;
                    break;
                }
            }
        }

        if digits == 0 {
            *value = 0;
            self.fail = true;
            return;
        }
        let signed = if negative { -magnitude } else { magnitude };
        match i32::try_from(signed) {
            Ok(v) => *value = v,
            Err(_) => {
                *value = if negative { i32::MIN } else { i32::MAX };
                self.fail = true;
            }
        }
    }

    /// `ignore(1, '\n')`: extracts one character.
    pub fn ignore_one(&mut self) {
        if !self.good() {
            self.fail = true;
            return;
        }
        match self.peek() {
            Some(_) => self.bump(),
            None => self.eof = true,
        }
    }

    /// `std::getline(cin, str)`: the line without its `'\n'`. A failed
    /// stream leaves `str` untouched; nothing to read fails the stream.
    pub fn getline(&mut self, str: &mut String) {
        if !self.good() {
            self.fail = true;
            return;
        }
        let mut line = Vec::new();
        let mut extracted = 0usize;
        loop {
            match self.peek() {
                Some(b'\n') => {
                    self.bump();
                    break;
                }
                Some(c) => {
                    line.push(c);
                    self.bump();
                    extracted += 1;
                }
                None => {
                    self.eof = true;
                    if extracted == 0 {
                        self.fail = true;
                    }
                    break;
                }
            }
        }
        *str = String::from_utf8_lossy(&line).into_owned();
    }
}

/// `run_scraper_cmdline()` on the terminal.
pub fn run_scraper_cmdline() -> i32 {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    run_scraper_cmdline_io(stdin.lock(), &mut out, true)
}

/// `run_scraper_cmdline()` reading `input` and writing `out` (ES's
/// `std::cin` / `std::cout`); `install_signal_handler` installs ES's
/// `SIGINT` handler.
pub fn run_scraper_cmdline_io<R: BufRead, W: Write>(
    input: R,
    out: &mut W,
    install_signal_handler: bool,
) -> i32 {
    let mut cin = Cin::new(input);

    // std::ostream errors are ignored; std::cin is tied to std::cout, which
    // is flushed before every read
    macro_rules! out {
        ($($arg:tt)*) => {{
            let _ = write!(out, $($arg)*);
        }};
    }
    macro_rules! flush {
        () => {{
            let _ = out.flush();
        }};
    }

    out!("MiSTerStation scraper\n");
    out!("=====================\n");
    out!("\n");

    if install_signal_handler {
        install_interrupt_handler();
    }

    //==================================================================================
    //filter
    //==================================================================================
    const FILTER_MISSING_IMAGES: i32 = 0;
    const FILTER_ALL: i32 = 1;

    // ES leaves it uninitialized (read before any successful extraction
    // when the terminal is closed); 0 here
    let mut filter_choice: i32 = 0;
    loop {
        out!("Select filter for games to be scraped:\n");
        out!("{FILTER_MISSING_IMAGES} - games missing images\n");
        out!("{FILTER_ALL} - all games period, can overwrite existing metadata\n");

        flush!();
        cin.read_int(&mut filter_choice);
        cin.ignore_one(); //skip the unconsumed newline

        if !(FILTER_MISSING_IMAGES..=FILTER_ALL).contains(&filter_choice) {
            // ES bug fixed: once the stream has failed (closed terminal)
            // with an invalid value stored, ES loops forever; the question
            // ends instead
            if cin.fail {
                break;
            }
            continue;
        }
        break;
    }

    out!("\n");

    //==================================================================================
    //platforms
    //==================================================================================

    let mut systems: Vec<SystemDataRef> = Vec::new();

    out!("You can scrape only specific platforms, or scrape all of them.\n");
    out!("Would you like to scrape all platforms? (y/n)\n");

    let mut system_choice = String::new();
    flush!();
    cin.getline(&mut system_choice);

    if system_choice == "y" || system_choice == "Y" {
        out!("Will scrape all platforms.\n");
        for i in system_data::system_vector() {
            out!("   {} ({} games)\n", i.get_name(), i.get_game_count());
            systems.push(i);
        }
    } else {
        let mut sys_name = String::new();

        out!("Enter the names of the platforms you would like to scrape, one at a time.\n");
        out!("Type nothing and press enter when you are ready to continue.\n");

        loop {
            for i in system_data::system_vector() {
                if systems.iter().any(|s| std::rc::Rc::ptr_eq(s, &i)) {
                    out!(" C ");
                } else {
                    out!("   ");
                }

                out!("\"{}\" ({} games)\n", i.get_name(), i.get_game_count());
            }

            flush!();
            cin.getline(&mut sys_name);

            // ES bug fixed: a failed read (closed terminal) leaves a
            // non-empty name untouched and ES loops forever; it ends the
            // list instead
            if sys_name.is_empty() || cin.fail {
                break;
            }

            let mut found = false;
            for i in system_data::system_vector() {
                if i.get_name() == sys_name {
                    systems.push(i);
                    found = true;
                    break;
                }
            }

            if !found {
                out!("System not found.\n");
            }
        }
    }

    //==================================================================================
    //manual mode
    //==================================================================================

    out!("\n");
    out!("You can let the scraper try to automatically choose the best result, or\n");
    out!("you can manually approve each result. This \"manual mode\" is much more accurate.\n");
    out!("It is highly recommended you use manual mode unless you have a very large collection.\n");
    out!("Scrape in manual mode? (y/n)\n");

    let mut manual_mode_str = String::new();
    flush!();
    cin.getline(&mut manual_mode_str);

    let manual_mode;

    if manual_mode_str == "y" || manual_mode_str == "Y" {
        manual_mode = true;
        out!("Scraping in manual mode!\n");
    } else {
        manual_mode = false;
        out!("Scraping in automatic mode!\n");
    }

    //==================================================================================
    //scraping
    //==================================================================================
    out!("\n");
    out!("Alright, let's do this thing!\n");
    out!("=============================\n");

    // What ES has commented out here (kept as is, it uses an API that is
    // gone):
    /*
    std::shared_ptr<Scraper> scraper = Settings::getInstance()->getScraper();
    for(auto sysIt = systems.cbegin(); sysIt != systems.cend(); sysIt++)
    {
        std::vector<FileData*> files = (*sysIt)->getRootFolder()->getFilesRecursive(GAME);

        ScraperSearchParams params;
        params.system = (*sysIt);

        for(auto gameIt = files.cbegin(); gameIt != files.cend(); gameIt++)
        {
            params.nameOverride = "";
            params.game = *gameIt;

            //print original search term
            out << getCleanFileName(params.game->getPath()) << "...\n";

            //need to take into account filter_choice
            if(filter_choice == FILTER_MISSING_IMAGES)
            {
                if(!params.game->metadata.get("image").empty()) //maybe should also check if the image file exists/is a URL
                {
                    out << "   Skipping, metadata \"image\" entry is not empty.\n";
                    continue;
                }
            }

            //actually get some results
            do {
                std::vector<MetaDataList> mdls = scraper->getResults(params);

                //no results
                if(mdls.size() == 0)
                {
                    if(manual_mode)
                    {
                        //in manual mode let the user enter a custom search
                        out << "   NO RESULTS FOUND! Enter a new name to search for, or nothing to skip.\n";

                        std::getline(std::cin, params.nameOverride);

                        if(params.nameOverride.empty())
                        {
                            out << "   Skipping...\n";
                            break;
                        }

                        continue;

                    }else{
                        out << "   NO RESULTS FOUND! Skipping...\n";
                        break;
                    }
                }

                //some results
                if(manual_mode)
                {
                    //print list of choices
                    for(unsigned int i = 0; i < mdls.size(); i++)
                    {
                        out << "   " << i << " - " << mdls.at(i).get("name") << "\n";
                    }

                    int choice = -1;
                    std::string choice_str;

                    out << "Your choice: ";

                    std::getline(std::cin, choice_str);
                    std::stringstream choice_buff(choice_str); //convert to int
                    choice_buff >> choice;

                    if(choice >= 0 && choice < (int)mdls.size())
                    {
                        params.game->metadata = mdls.at(choice);
                        break;
                    }else{
                        out << "Invalid choice.\n";
                        continue;
                    }

                }else{
                    //automatic mode
                    //always choose the first choice
                    out << "   name -> " << mdls.at(0).get("name") << "\n";
                    params.game->metadata = mdls.at(0);
                    break;
                }

            } while(true);

            out << "===================\n";
        }
    }

    out << "\n\n";
    out << "Downloading boxart...\n";

    for(auto sysIt = systems.cbegin(); sysIt != systems.cend(); sysIt++)
    {
        std::vector<FileData*> files = (*sysIt)->getRootFolder()->getFilesRecursive(GAME);

        for(auto gameIt = files.cbegin(); gameIt != files.cend(); gameIt++)
        {
            FileData* game = *gameIt;
            const std::vector<MetaDataDecl>& mdd = game->metadata.getMDD();
            for(auto i = mdd.cbegin(); i != mdd.cend(); i++)
            {
                std::string key = i->key;
                std::string url = game->metadata.get(key);

                if(i->type == MD_IMAGE_PATH && HttpReq::isUrl(url))
                {
                    std::string urlShort = url.substr(0, url.length() > 35 ? 35 : url.length());
                    if(url.length() != urlShort.length()) urlShort += "...";

                    out << "   " << game->metadata.get("name") << " [from: " << urlShort << "]...\n";

                    ScraperSearchParams p;
                    p.game = game;
                    p.system = *sysIt;
                    game->metadata.set(key, downloadImage(url, getSaveAsPath(p, key, url)));
                    if(game->metadata.get(key).empty())
                    {
                        out << "     FAILED! Skipping.\n";
                        game->metadata.set(key, url); //result URL to what it was if download failed, retry some other time
                    }
                }
            }
        }
    }


    out << "\n\n";
    out << "==============================\n";
    out << "SCRAPE COMPLETE!\n";
    out << "==============================\n";
    */
    // (the choices are only used by the block above)
    let _ = (filter_choice, &systems, manual_mode);

    out!("\n\n");
    out!("ACTUALLY THIS IS STILL TODO\n");
    flush!();

    0
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;
    use crate::app::file_data::{FileData, FileType};
    use crate::app::system_data::{SystemEnvironmentData, with_system_vector};
    use crate::core::utils::file_system_util::test_home_lock;

    const HEADER: &str = "MiSTerStation scraper\n=====================\n\n";
    const FILTER: &str = "Select filter for games to be scraped:\n0 - games missing images\n1 - all games period, can overwrite existing metadata\n";
    const PLATFORMS: &str = "\nYou can scrape only specific platforms, or scrape all of them.\nWould you like to scrape all platforms? (y/n)\n";
    const ENTER: &str = "Enter the names of the platforms you would like to scrape, one at a time.\nType nothing and press enter when you are ready to continue.\n";
    const MANUAL: &str = "\nYou can let the scraper try to automatically choose the best result, or\nyou can manually approve each result. This \"manual mode\" is much more accurate.\nIt is highly recommended you use manual mode unless you have a very large collection.\nScrape in manual mode? (y/n)\n";
    const TAIL: &str = "\nAlright, let's do this thing!\n=============================\n\n\nACTUALLY THIS IS STILL TODO\n";

    fn run(input: &str) -> String {
        let mut out = Vec::new();
        assert_eq!(run_scraper_cmdline_io(input.as_bytes(), &mut out, false), 0);
        String::from_utf8(out).unwrap()
    }

    fn systems() {
        let mut list = Vec::new();
        for (name, games) in [("nes", 2), ("snes", 1)] {
            let env = Rc::new(SystemEnvironmentData::default());
            let system = SystemData::new(name, name, env.clone(), name, true);
            for i in 0..games {
                let game = FileData::new(
                    FileType::Game,
                    &format!("/roms/{name}/{i}.rom"),
                    &env,
                    &system,
                );
                system.get_root_folder().add_child(&game);
            }
            list.push(system);
        }
        with_system_vector(|v| *v = list);
    }

    #[test]
    fn all_platforms_manual() {
        let _lock = test_home_lock();
        systems();
        assert_eq!(
            run("1\ny\ny\n"),
            format!(
                "{HEADER}{FILTER}{PLATFORMS}Will scrape all platforms.\n   nes (2 games)\n   snes (1 games)\n{MANUAL}Scraping in manual mode!\n{TAIL}"
            )
        );
        with_system_vector(Vec::clear);
    }

    #[test]
    fn chosen_platforms_automatic() {
        let _lock = test_home_lock();
        systems();
        let list = "   \"nes\" (2 games)\n   \"snes\" (1 games)\n";
        let chosen = "   \"nes\" (2 games)\n C \"snes\" (1 games)\n";
        // an invalid choice asks again
        assert_eq!(
            run("5\n0\nn\nsnes\nmegadrive\n\nN\n"),
            format!(
                "{HEADER}{FILTER}{FILTER}{PLATFORMS}{ENTER}{list}{chosen}System not found.\n{chosen}{MANUAL}Scraping in automatic mode!\n{TAIL}"
            )
        );
        with_system_vector(Vec::clear);
    }

    #[test]
    fn broken_input() {
        let _lock = test_home_lock();
        with_system_vector(Vec::clear);
        // not a number: the value is 0 and every later read fails
        assert_eq!(
            run("abc\ny\ny\n"),
            format!(
                "{HEADER}{FILTER}{PLATFORMS}{ENTER}{MANUAL}Scraping in automatic mode!\n{TAIL}"
            )
        );
        // closed terminal
        assert_eq!(
            run(""),
            format!(
                "{HEADER}{FILTER}{PLATFORMS}{ENTER}{MANUAL}Scraping in automatic mode!\n{TAIL}"
            )
        );
        // ES bug fixed: a closed terminal after an invalid number or a
        // platform name ends the question (ES loops forever)
        assert_eq!(
            run("5\n"),
            format!(
                "{HEADER}{FILTER}{FILTER}{PLATFORMS}{ENTER}{MANUAL}Scraping in automatic mode!\n{TAIL}"
            )
        );
        systems();
        let list = "   \"nes\" (2 games)\n   \"snes\" (1 games)\n";
        let chosen = "   \"nes\" (2 games)\n C \"snes\" (1 games)\n";
        assert_eq!(
            run("0\nn\nsnes"),
            format!(
                "{HEADER}{FILTER}{PLATFORMS}{ENTER}{list}{chosen}{MANUAL}Scraping in automatic mode!\n{TAIL}"
            )
        );
        with_system_vector(Vec::clear);
        // the rest of the line after the number (but one character) is
        // the next answer
        assert_eq!(
            run("1y\n\nY\n"),
            format!("{HEADER}{FILTER}{PLATFORMS}{ENTER}{MANUAL}Scraping in manual mode!\n{TAIL}")
        );
    }

    /// Set in the child process of `interrupt_quits_at_once`.
    const INTERRUPT_CHILD: &str = "MISTERSTATION_TEST_SCRAPE_INTERRUPT";

    #[test]
    fn interrupt_quits_at_once() {
        if std::env::var_os(INTERRUPT_CHILD).is_some() {
            // the child: blocked reading a pipe nobody writes, a SIGINT
            // sent to the process (another thread may get it) ends the
            // read; the reading thread deletes the (empty) systems and
            // exits
            let _lock = test_home_lock();
            with_system_vector(Vec::clear);
            let mut fds = [0; 2];
            // SAFETY: pipe(2) with a valid array of two descriptors.
            assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
            // SAFETY: the read end is ours alone from here.
            let read_end =
                unsafe { <std::fs::File as std::os::fd::FromRawFd>::from_raw_fd(fds[0]) };
            install_interrupt_handler();
            std::thread::spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(100));
                // SAFETY: kill(2) on this process.
                unsafe { libc::kill(libc::getpid(), libc::SIGINT) };
            });
            let mut cin = Cin::new(std::io::BufReader::new(read_end));
            let mut line = String::new();
            cin.getline(&mut line);
            // not reached: the process exits with 1
            std::process::exit(2);
        }

        // ES bug fixed: the handler slept 50 s before quitting
        let start = std::time::Instant::now();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "app::scraper_cmd_line::tests::interrupt_quits_at_once",
                "--exact",
                "--test-threads=1",
            ])
            .env(INTERRUPT_CHILD, "1")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(1));
        assert!(start.elapsed() < std::time::Duration::from_secs(20));
    }

    #[test]
    fn istream_rules() {
        let mut cin = Cin::new(&b"  -12 x\n99999999999\nlast"[..]);
        let mut v = 5;
        cin.read_int(&mut v);
        assert_eq!(v, -12);
        cin.ignore_one();
        let mut s = String::from("old");
        cin.getline(&mut s);
        assert_eq!(s, "x");
        cin.read_int(&mut v);
        assert_eq!(v, i32::MAX);
        cin.getline(&mut s);
        assert_eq!(s, "x"); // failed: untouched

        let mut cin = Cin::new(&b"last"[..]);
        cin.getline(&mut s);
        assert_eq!(s, "last"); // eof without failure
        cin.getline(&mut s);
        assert_eq!(s, "last");
        cin.read_int(&mut v);
        assert_eq!(v, i32::MAX); // untouched
    }
}
