//! The control center's commands (the behavior of Batocera's `CcShell`),
//! run off the UI thread.
//!
//! A *template* is a text with `${...}` parts, each replaced by what its
//! command prints. Two kinds of commands:
//!
//! * a shell command, stopped (with everything it started) after 3 s;
//! * `es:/path .field`, a question to the frontend's own web API: the text
//!   of a field of the JSON answer, or the whole answer without a field.
//!
//! An answer is reused for the time the caller gives, and a command asked
//! twice at the same time runs once. The answers come back as [`Reply`]s,
//! taken by the owner on the UI thread ([`Shell::take`]); a posted answer
//! wakes the main loop. Nothing runs, and no thread exists, before the
//! first question; the threads end with the [`Shell`].

use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::net::SocketAddr;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::app::scrapers::rapid_json::{Document, Value};
use crate::app::services::http_server;
use crate::core::power_saver;
use crate::core::sys;
use crate::core::utils::c_num::format_g;

/// The commands run at the same time.
const WORKERS: usize = 3;
/// How long a command may take to print its answer.
pub const COMMAND_TIMEOUT: Duration = Duration::from_secs(3);
/// The waits and the largest answer of a question to the web API.
const API_LIMITS: http_server::Limits = http_server::Limits {
    connect: Duration::from_secs(1),
    io: Duration::from_secs(2),
    max_body: 1024 * 1024,
};
/// The most a command may print.
const MAX_OUTPUT: u64 = 1024 * 1024;

/// What the owner of a [`Shell`] gets back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply<T> {
    /// The expanded template asked with this tag.
    Text(T, String),
    /// The action run with this tag ended.
    Done(T),
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether `template` holds a command.
#[must_use]
pub fn has_commands(template: &str) -> bool {
    template.contains("${")
}

/// The end of the command starting at the head of `s` (after its `${`):
/// the matching brace, the commands holding awk programs and shell groups.
fn command_end(s: &str) -> Option<usize> {
    let mut depth = 1;
    for (i, c) in s.bytes().enumerate() {
        match c {
            b'{' => depth += 1,
            b'}' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return Some(i);
        }
    }
    None
}

/// `template` with each command replaced by `resolve`'s answer. A command
/// without its closing brace is left as written.
fn expand_with(template: &str, mut resolve: impl FnMut(&str) -> String) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some(start) = rest.find("${") {
        let body = &rest[start + 2..];
        let Some(end) = command_end(body) else {
            break;
        };
        out.push_str(&rest[..start]);
        out.push_str(&resolve(body[..end].trim()));
        rest = &body[end + 1..];
    }
    out.push_str(rest);
    out
}

/// `text` as one word of a shell command.
#[must_use]
pub fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

fn sh(command: &str) -> Command {
    let mut c = Command::new("/bin/sh");
    c.args(["-c", command])
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    c
}

/// What `command` prints, without the spaces and line ends at its end;
/// empty when it prints `null` (`jq`'s answer for nothing) or cannot run.
/// After `timeout` it is killed with everything it started, and what it
/// printed so far is returned.
#[must_use]
pub fn capture(command: &str, timeout: Duration) -> String {
    let spawned = sh(command).stdout(Stdio::piped()).process_group(0).spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(e) => {
            log::warn!("ControlCenter: {command}: {e}");
            return String::new();
        }
    };
    let mut out = Vec::new();
    if let Some(mut pipe) = child.stdout.take() {
        let deadline = Instant::now() + timeout;
        let mut buf = [0; 4096];
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let ready = !left.is_zero()
                && sys::poll_in(
                    &pipe,
                    i32::try_from(left.as_millis()).unwrap_or(i32::MAX).max(1),
                )
                .unwrap_or(false);
            if !ready {
                if Instant::now() < deadline {
                    continue;
                }
                log::warn!("ControlCenter: command timed out: {command}");
                kill_group(&child);
                break;
            }
            match pipe.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => out.extend_from_slice(&buf[..n]),
            }
            if out.len() as u64 > MAX_OUTPUT {
                log::warn!("ControlCenter: too much output: {command}");
                kill_group(&child);
                break;
            }
        }
    }
    let _ = child.wait();
    let text = String::from_utf8_lossy(&out);
    let text = text.trim_end_matches(['\n', '\r', ' ']);
    if text.eq_ignore_ascii_case("null") {
        return String::new();
    }
    text.to_owned()
}

/// Kills the process group `child` leads.
fn kill_group(child: &std::process::Child) {
    if let Ok(pid) = i32::try_from(child.id()) {
        let _ = sys::process::kill(-pid, libc::SIGKILL);
    }
}

/// Runs `command` in a group of its own without waiting for it: it goes
/// on when the control center, or the frontend, is gone.
pub fn spawn_detached(command: &str) {
    log::info!("ControlCenter: spawn {command}");
    // the shell started here ends at once, so nothing is left to wait for
    let started = Command::new("/bin/sh")
        .args(["-c", "eval \"$1\" &", "sh", command])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .status();
    if let Err(e) = started {
        log::warn!("ControlCenter: {command}: {e}");
    }
}

/// A JSON value as the text of a template: nothing for `false`, `null`
/// and the containers.
fn json_text(value: &Value) -> String {
    match value {
        Value::String(_) => value.get_string().into_owned(),
        Value::True => "true".to_owned(),
        Value::Int(i) => i.to_string(),
        // (a 64-bit integer is written as one)
        #[allow(clippy::cast_possible_truncation)]
        Value::Number(n) if n.fract() == 0.0 && n.abs() < 9e15 => (*n as i64).to_string(),
        Value::Number(n) => format_g(*n, 6),
        _ => String::new(),
    }
}

/// The answer to `es:<path> .<field>` in the API's `body`.
fn api_answer(body: &str, field: &str) -> String {
    let doc = Document::parse(body.as_bytes());
    if doc.has_parse_error() {
        // (a plain text route)
        return if field.is_empty() {
            body.to_owned()
        } else {
            String::new()
        };
    }
    if !field.is_empty() {
        return json_text(doc.root().get(field));
    }
    match doc.root() {
        Value::Array(a) if a.is_empty() => String::new(),
        Value::Object(o) if o.is_empty() => String::new(),
        Value::Array(_) | Value::Object(_) => body.to_owned(),
        other => json_text(other),
    }
}

/// The path and the field of an `es:` question (without its `es:`).
fn split_query(query: &str) -> (&str, &str) {
    let (path, field) = query.split_once(' ').unwrap_or((query, ""));
    let field = field.trim();
    (path, field.strip_prefix('.').unwrap_or(field))
}

/// `GET path` on the frontend's web API at `addr`: the status and the
/// body, 0 when it does not answer. `etag` is sent and updated.
pub fn api_get(addr: SocketAddr, path: &str, etag: &mut String) -> (u16, String) {
    let condition = format!("If-None-Match: {etag}");
    let headers: &[&str] = if etag.is_empty() { &[] } else { &[&condition] };
    match http_server::request(addr, "GET", path, headers, &[], API_LIMITS) {
        Ok(answer) => {
            answer.header("etag").unwrap_or("").clone_into(etag);
            let body = String::from_utf8_lossy(&answer.body).into_owned();
            (answer.status, body)
        }
        Err(_) => (0, String::new()),
    }
}

/// The last answer of a command.
#[derive(Default)]
struct Answer {
    /// Only one thread at a time runs the command: the others wait and use
    /// its answer.
    state: Mutex<AnswerState>,
}

#[derive(Default)]
struct AnswerState {
    text: String,
    etag: String,
    at: Option<Instant>,
}

type Job = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct Queue {
    jobs: VecDeque<Job>,
    /// The threads serving this queue.
    threads: usize,
    closed: bool,
}

/// What the threads share with the [`Shell`].
struct Shared<T> {
    api: SocketAddr,
    questions: Mutex<Queue>,
    asked: Condvar,
    /// The actions, run one after the other in the order of the presses.
    actions: Mutex<Queue>,
    answers: Mutex<HashMap<String, Arc<Answer>>>,
    inbox: Mutex<Vec<Reply<T>>>,
}

impl<T: Send + 'static> Shared<T> {
    fn answer_of(&self, key: &str) -> Arc<Answer> {
        let mut answers = lock(&self.answers);
        if let Some(a) = answers.get(key) {
            return a.clone();
        }
        let a = Arc::new(Answer::default());
        answers.insert(key.to_owned(), a.clone());
        a
    }

    /// The answer to `command`, at most `ttl` old.
    fn resolve(&self, command: &str, ttl: Duration) -> String {
        let Some(query) = command.strip_prefix("es:") else {
            return self.fresh(command, ttl, |state| {
                state.text = capture(command, COMMAND_TIMEOUT);
            });
        };
        let (path, field) = split_query(query);
        // (the fields of one route share its answer)
        let body = self.fresh(&format!("es:{path}"), ttl, |state| {
            let (status, body) = api_get(self.api, path, &mut state.etag);
            match status {
                200 => state.text = body,
                304 => {}
                _ => {
                    state.text.clear();
                    state.etag.clear();
                }
            }
        });
        api_answer(&body, field)
    }

    fn fresh(&self, key: &str, ttl: Duration, ask: impl FnOnce(&mut AnswerState)) -> String {
        let asked = Instant::now();
        let answer = self.answer_of(key);
        let mut state = lock(&answer.state);
        // (`asked`: another thread got this answer while this one waited)
        let usable = |at: Instant| at >= asked || at.elapsed() < ttl;
        if !state.at.is_some_and(usable) {
            ask(&mut state);
            state.at = Some(Instant::now());
        }
        state.text.clone()
    }

    fn post(&self, reply: Reply<T>) {
        lock(&self.inbox).push(reply);
        power_saver::push_refresh_event();
    }

    fn serve_questions(&self) {
        loop {
            let mut queue = lock(&self.questions);
            let job = loop {
                if queue.closed {
                    return;
                }
                if let Some(job) = queue.jobs.pop_front() {
                    break job;
                }
                queue = self
                    .asked
                    .wait(queue)
                    .unwrap_or_else(PoisonError::into_inner);
            };
            drop(queue);
            job();
        }
    }

    /// Runs the queued actions, then ends.
    fn serve_actions(&self) {
        loop {
            let mut queue = lock(&self.actions);
            let Some(job) = queue.jobs.pop_front() else {
                queue.threads = 0;
                return;
            };
            drop(queue);
            job();
        }
    }
}

/// See the [module](self).
pub struct Shell<T: Send + 'static> {
    shared: Arc<Shared<T>>,
}

impl<T: Send + 'static> Drop for Shell<T> {
    /// The questions not asked yet are dropped, the actions not run yet
    /// still are (the user pressed the buttons).
    fn drop(&mut self) {
        let mut queue = lock(&self.shared.questions);
        queue.closed = true;
        queue.jobs.clear();
        drop(queue);
        self.shared.asked.notify_all();
    }
}

impl<T: Send + 'static> Shell<T> {
    /// A shell whose `es:` questions go to the web API at `api`.
    #[must_use]
    pub fn new(api: SocketAddr) -> Self {
        // (the answers wake the main loop)
        power_saver::enable_refresh_events();
        Self {
            shared: Arc::new(Shared {
                api,
                questions: Mutex::default(),
                asked: Condvar::new(),
                actions: Mutex::default(),
                answers: Mutex::default(),
                inbox: Mutex::new(Vec::new()),
            }),
        }
    }

    fn start(name: &str, body: impl FnOnce() + Send + 'static) -> bool {
        match std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(body)
        {
            Ok(_) => true,
            Err(e) => {
                log::error!("ControlCenter: no thread: {e}");
                false
            }
        }
    }

    /// Expands `template` and answers [`Reply::Text`] with `tag`. The
    /// answers of its commands may be `ttl` old.
    pub fn expand(&self, template: &str, ttl: Duration, tag: T) {
        if !has_commands(template) {
            self.shared.post(Reply::Text(tag, template.to_owned()));
            return;
        }
        let shared = self.shared.clone();
        let template = template.to_owned();
        let mut queue = lock(&self.shared.questions);
        queue.jobs.push_back(Box::new(move || {
            let text = expand_with(&template, |command| shared.resolve(command, ttl));
            shared.post(Reply::Text(tag, text));
        }));
        if queue.threads < WORKERS {
            let shared = self.shared.clone();
            if Self::start("cc-shell", move || shared.serve_questions()) {
                queue.threads += 1;
            }
        }
        drop(queue);
        self.shared.asked.notify_one();
    }

    /// Answers [`Reply::Text`] with what `command` prints within `timeout`,
    /// asked on a thread of its own: a download holds nothing else.
    pub fn ask(&self, command: &str, timeout: Duration, tag: T) {
        let shared = self.shared.clone();
        let command = command.to_owned();
        Self::start("cc-fetch", move || {
            shared.post(Reply::Text(tag, capture(&command, timeout)));
        });
    }

    /// Runs `command`, after the ones asked before, and answers
    /// [`Reply::Done`] with `tag` (if any) when it ended. Its output is
    /// dropped and it may take its time: what it leaves in the background
    /// holds nothing.
    pub fn run(&self, command: &str, tag: Option<T>) {
        log::info!("ControlCenter: run {command}");
        let shared = self.shared.clone();
        let command = command.to_owned();
        let mut queue = lock(&self.shared.actions);
        queue.jobs.push_back(Box::new(move || {
            if let Err(e) = sh(&command).stdout(Stdio::null()).status() {
                log::warn!("ControlCenter: {command}: {e}");
            }
            if let Some(tag) = tag {
                shared.post(Reply::Done(tag));
            }
        }));
        if queue.threads == 0 {
            let shared = self.shared.clone();
            if Self::start("cc-actions", move || shared.serve_actions()) {
                queue.threads = 1;
            }
        }
    }

    /// Forgets the answers of `template`'s commands: the next question
    /// runs them again.
    pub fn invalidate(&self, template: &str) {
        expand_with(template, |command| {
            let key = match command.strip_prefix("es:") {
                Some(query) => &command[..3 + split_query(query).0.len()],
                None => command,
            };
            // (being asked right now: that answer stays usable only for
            // the ones already waiting for it)
            lock(&self.shared.answers).remove(key);
            String::new()
        });
    }

    /// The answers since the last call.
    #[must_use]
    pub fn take(&self) -> Vec<Reply<T>> {
        std::mem::take(&mut *lock(&self.shared.inbox))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{WAIT, wait_until};
    use std::net::TcpListener;

    fn nowhere() -> SocketAddr {
        // a port nothing listens on
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap()
    }

    fn replies<T: Send + Clone + 'static>(shell: &Shell<T>, n: usize) -> Vec<Reply<T>> {
        let mut got = Vec::new();
        assert!(wait_until(WAIT, || {
            got.extend(shell.take());
            got.len() >= n
        }));
        got
    }

    #[test]
    fn templates_keep_their_braces() {
        let upper = |c: &str| format!("<{c}>");
        assert_eq!(expand_with("plain", upper), "plain");
        assert_eq!(expand_with("a ${ b } c", upper), "a <b> c");
        assert_eq!(
            expand_with("${awk '{print $1}'}${x}!", upper),
            "<awk '{print $1}'><x>!"
        );
        // no closing brace: as written
        assert_eq!(expand_with("a ${b {c}", upper), "a ${b {c}");
        assert_eq!(expand_with("${é}é", upper), "<é>é");
    }

    #[test]
    fn a_word_is_quoted_for_the_shell() {
        let word = "it's $HOME `x`";
        assert_eq!(capture(&format!("printf %s {}", quote(word)), WAIT), word);
    }

    #[test]
    fn commands_are_captured_and_bounded() {
        assert_eq!(capture("echo ' a b '; echo", WAIT), " a b");
        assert_eq!(capture("echo NULL", WAIT), "");
        assert_eq!(capture("echo err >&2", WAIT), "");
        let start = Instant::now();
        // the background child holds the pipe: killed with its group
        let out = capture("echo a; sleep 30 & sleep 30", Duration::from_millis(200));
        assert_eq!(out, "a");
        assert!(start.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn json_answers_become_texts() {
        let body =
            r#"{"name":"Sonic","on":true,"off":false,"n":12,"f":0.5,"big":5000000000,"o":{}}"#;
        for (field, text) in [
            ("name", "Sonic"),
            ("on", "true"),
            ("off", ""),
            ("n", "12"),
            ("f", "0.5"),
            ("big", "5000000000"),
            ("o", ""),
            ("missing", ""),
        ] {
            assert_eq!(api_answer(body, field), text, "{field}");
        }
        assert_eq!(api_answer(body, ""), body);
        assert_eq!(api_answer("[]", ""), "");
        assert_eq!(api_answer("{}", ""), "");
        assert_eq!(api_answer("12 / 40", ""), "12 / 40");
        assert_eq!(api_answer("12 / 40", "x"), "");
        assert_eq!(split_query("/music .enabled"), ("/music", "enabled"));
        assert_eq!(split_query("/music"), ("/music", ""));
    }

    #[test]
    fn answers_are_reused_until_they_are_too_old() {
        let _lock = crate::core::test_lock::lock();
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        let command = format!("${{echo x >>{0}; wc -l <{0} | tr -d ' '}}", log.display());
        let shell = Shell::new(nowhere());
        let keep = Duration::from_secs(1000);
        shell.expand("no command", keep, 0);
        assert_eq!(replies(&shell, 1), [Reply::Text(0, "no command".into())]);
        shell.expand(&command, keep, 1);
        assert_eq!(replies(&shell, 1), [Reply::Text(1, "1".into())]);
        shell.expand(&command, keep, 2);
        assert_eq!(replies(&shell, 1), [Reply::Text(2, "1".into())]);
        shell.expand(&command, Duration::ZERO, 3);
        assert_eq!(replies(&shell, 1), [Reply::Text(3, "2".into())]);
        shell.invalidate(&command);
        shell.expand(&command, keep, 4);
        assert_eq!(replies(&shell, 1), [Reply::Text(4, "3".into())]);
    }

    #[test]
    fn actions_run_in_order_and_say_when_they_ended() {
        let _lock = crate::core::test_lock::lock();
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        let shell = Shell::new(nowhere());
        shell.run(&format!("sleep 0.1; echo a >>{}", log.display()), Some(1));
        shell.run(&format!("echo b >>{}", log.display()), None);
        shell.run(&format!("echo c >>{}", log.display()), Some(3));
        assert_eq!(replies(&shell, 2), [Reply::Done(1), Reply::Done(3)]);
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "a\nb\nc\n");
    }

    #[test]
    fn an_api_that_does_not_answer_is_nothing() {
        let _lock = crate::core::test_lock::lock();
        let shell = Shell::new(nowhere());
        shell.expand("[${es:/music .title}]", Duration::ZERO, ());
        assert_eq!(replies(&shell, 1), [Reply::Text((), "[]".into())]);
    }

    #[test]
    fn a_detached_command_goes_on_alone() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("it's done");
        let start = Instant::now();
        spawn_detached(&format!(
            "sleep 0.3; touch {}",
            quote(&file.display().to_string())
        ));
        assert!(start.elapsed() < Duration::from_secs(10));
        assert!(wait_until(WAIT, || file.exists()));
    }
}
