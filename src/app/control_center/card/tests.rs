use super::*;
use crate::app::guis::gui_settings::test_util::*;
use crate::core::backend::keycodes::SDLK_UP as KEY_UP;
use crate::core::components::test_util::Recorder;
use crate::core::input_config::{DEVICE_KEYBOARD, InputType};
use crate::core::mouse::test_util as pointer;
use crate::test_support::{pump_until, refused_port};

struct Test {
    // (dropped first: the window's GUIs, then the renderer)
    env: Env,
    _screen: Recorder,
    id: ComponentId,
    _port: std::os::fd::OwnedFd,
}

impl Test {
    /// The card described by `body` (`{dir}`: a folder of its own), slid
    /// in.
    fn new(body: &str) -> Self {
        let env = Env::new();
        let screen = Recorder::install(1280, 720);
        let dir = env.home.path().to_str().unwrap();
        let xml = env.home.path().join("card.xml");
        let body = format!("<features>{body}</features>").replace("{dir}", dir);
        std::fs::write(&xml, body).unwrap();
        let (port, number) = refused_port();
        let mut card = GuiControlCenter::new(&Setup {
            host: Host::Frontend,
            xml: xml.to_str().unwrap(),
            fit_content: true,
            output_height: 720.0,
            api: SocketAddr::from(([127, 0, 0, 1], number)),
            history: None,
        });
        card.open();
        let id = card.id();
        window::push_gui(gui_component::make(card));
        let test = Self {
            env,
            _screen: screen,
            id,
            _port: port,
        };
        for _ in 0..30 {
            window::update(16);
        }
        assert_eq!(test.with(|c| c.slide), Slide::In(1.0));
        test
    }

    fn with<R>(&self, f: impl FnOnce(&mut GuiControlCenter) -> R) -> R {
        let mut result = None;
        assert!(with_card(self.id, |card| result = Some(f(card))));
        result.unwrap()
    }

    fn is_shown(&self) -> bool {
        with_card(self.id, |_| {})
    }

    fn until(&self, what: impl Fn(&mut GuiControlCenter) -> bool) {
        pump_until(|| self.with(&what));
    }

    /// The text of the file `name`, once an action wrote it.
    fn written(&self, name: &str) -> String {
        let path = self.env.home.path().join(name);
        pump_until(|| std::fs::read_to_string(&path).is_ok_and(|t| t.ends_with('\n')));
        std::fs::read_to_string(&path).unwrap()
    }

    /// The item labelled `label`.
    fn item(&self, label: &str) -> ItemId {
        self.with(|c| {
            let found = c.model.items.iter().find(|(_, i)| i.label == label);
            *found.expect(label).0
        })
    }

    fn focused(&self) -> String {
        self.with(|c| match c.focus {
            Focus::Item(id) => c.model.items[&id].label.clone(),
            other => format!("{other:?}"),
        })
    }

    fn value(&self, id: ItemId) -> String {
        self.with(|c| c.model.text(&c.model.items[&id]).to_owned())
    }

    /// The middle of `id` on the screen.
    fn middle(&self, id: ItemId) -> (i32, i32) {
        self.with(|c| {
            c.ensure_layout();
            let r = c.layout.place(id).rect;
            #[allow(clippy::cast_possible_truncation)]
            let top = (c.layout.top() - c.scroll) as i32;
            let card = c.layout.card;
            (card.x + r.x + r.w / 2, card.y + top + r.y + r.h / 2)
        })
    }
}

const TABS: &str = r#"
  <feature>
    <tab display="First" target="A"/>
    <tab display="Hidden" target="B" if="${true}"/>
    <tab display="Last" target="C"/>
  </feature>
  <hgroup name="A">
    <feature><button display="One" action="echo one >>{dir}/log"/></feature>
    <feature display="Level">
      <button display="Level -" action="x -5"/>
      <progressbar display="${cat {dir}/level || echo 40}" min="0" max="100"
        action_set="echo {value} >{dir}/level"/>
      <button display="Level +" action="x +5"/>
    </feature>
    <feature><button display="Two" action="a"/><button display="Three" action="b"/>
      <button display="Four" action="c"/></feature>
  </hgroup>
  <hgroup name="C"><feature><button display="End" action="d"/></feature></hgroup>
"#;

#[test]
fn the_pad_goes_through_the_lines_and_the_tabs() {
    let t = Test::new(TABS);
    assert_eq!(t.with(|c| c.layout.tabs.clone()), [0, 2]);
    assert_eq!(t.focused(), "One");
    t.env.press(KEY_UP);
    assert_eq!(t.focused(), "Tabs");
    t.env.press(KEY_RIGHT);
    assert_eq!(t.with(|c| c.tab), 2);
    t.env.press(KEY_RIGHT);
    assert_eq!(t.with(|c| c.tab), 0);
    t.env.press(KEY_DOWN);
    t.env.press(KEY_DOWN);
    assert_eq!(t.focused(), "Level");
    t.env.press(KEY_DOWN);
    assert_eq!(t.focused(), "Two");
    t.env.press(KEY_RIGHT);
    t.env.press(KEY_RIGHT);
    t.env.press(KEY_RIGHT);
    assert_eq!(t.focused(), "Four");
    t.env.press(KEY_UP);
    t.env.press(KEY_UP);
    assert_eq!(t.focused(), "One");
    t.env.press(KEY_A);
    assert_eq!(t.written("log"), "one\n");
}

#[test]
fn a_slider_steps_and_keeps_its_value_until_applied() {
    let t = Test::new(TABS);
    let level = t.item("Level");
    pump_until(|| t.value(level) == "40");
    t.env.press(KEY_DOWN);
    t.env.press(KEY_RIGHT);
    let shown = t.value(level);
    assert_ne!(shown, "40");
    assert_eq!(t.written("level").trim(), shown);
    // held: it goes on after the delay
    let key = |value| {
        let input = Input::new(DEVICE_KEYBOARD, InputType::Key, KEY_LEFT, value, false);
        window::input(&t.env.config, input);
    };
    key(1);
    let first = t.value(level);
    assert_eq!(first, "40");
    window::update(300);
    assert_eq!(t.value(level), first);
    window::update(300);
    assert_ne!(t.value(level), first);
    key(0);
    assert!(t.with(|c| c.repeat.is_none()));
}

#[test]
fn closing_slides_out_then_runs_what_waited() {
    let t = Test::new(
        r#"<hgroup name="X" display="X"><feature>
        <button display="Quit" action="echo quit >{dir}/log" afterclick="bcc_close"/>
        </feature></hgroup>"#,
    );
    t.env.press(KEY_A);
    assert!(t.is_shown());
    assert!(!t.env.home.path().join("log").exists());
    pump_until(|| !t.is_shown());
    assert_eq!(t.written("log"), "quit\n");
    assert!(t.env.home.path().exists());
}

#[test]
fn a_question_answers_no_first() {
    let t = Test::new(
        r#"<hgroup name="X" display="X"><feature>
        <button_confirm display="Reset" action="echo reset >{dir}/log"/>
        </feature></hgroup>"#,
    );
    t.env.press(KEY_A);
    assert!(top_is::<GuiMsgBox>());
    t.env.press(KEY_A);
    window::flush_deferred();
    assert!(!top_is::<GuiMsgBox>());
    t.env.press(KEY_A);
    t.env.press(KEY_LEFT);
    t.env.press(KEY_A);
    assert_eq!(t.written("log"), "reset\n");
}

const CHOICES: &str = r#"<hgroup name="X" display="X">
  <feature display="Quality">
    <text display="${cat {dir}/q || echo Low}"/>
    <choice display="Low" action="echo Low >{dir}/q"/>
    <choice display="High" action="echo High >{dir}/q"/>
  </feature>
  <feature display="Source">
    <choice_cmd display="${printf 'Radio\nFiles\n'}" action="echo >{dir}/s"
      action_arg="${printf 'r 1\nf\n'}"/>
  </feature></hgroup>"#;

#[test]
fn a_choice_applies_after_a_pause() {
    let t = Test::new(CHOICES);
    let quality = t.item("Quality");
    pump_until(|| t.value(quality) == "Low");
    t.env.press(KEY_RIGHT);
    window::update(800);
    assert_eq!(t.value(quality), "Low");
    window::update(200);
    assert_eq!(t.value(quality), "High");
    assert_eq!(t.written("q"), "High\n");
}

#[test]
fn a_list_of_a_command_gives_its_argument() {
    let t = Test::new(CHOICES);
    t.env.press(KEY_DOWN);
    t.env.press(KEY_A);
    t.until(|c| c.sheet.as_ref().is_some_and(|s| s.options.is_some()));
    window::render();
    assert!(t.with(|c| c.texts.contains("Radio")));
    t.env.press(KEY_B);
    assert!(t.with(|c| c.sheet.is_none()));
    t.env.press(KEY_A);
    t.until(|c| c.sheet.as_ref().is_some_and(|s| s.options.is_some()));
    t.env.press(KEY_A);
    assert_eq!(t.written("s"), "r 1\n");
}

#[test]
fn a_finger_uses_the_card() {
    let t = Test::new(TABS);
    pointer::init();
    window::render();
    // a tab
    let tab = t.with(|c| {
        let (card, r) = (c.layout.card, c.layout.tab_rects[1]);
        (card.x + r.x + r.w / 2, card.y + r.y + r.h / 2)
    });
    pointer::click(tab.0, tab.1);
    assert_eq!(t.with(|c| c.tab), 2);
    assert!(!t.with(|c| c.show_focus));
    let first = t.with(|c| {
        let (card, r) = (c.layout.card, c.layout.tab_rects[0]);
        (card.x + r.x + r.w / 2, card.y + r.y + r.h / 2)
    });
    pointer::click(first.0, first.1);
    // a slider dragged to its end
    let level = t.item("Level");
    let (x, y) = t.middle(level);
    pointer::press(x, y);
    pointer::move_to(x + 2000, y);
    pointer::release(x + 2000, y);
    assert_eq!(t.value(level), "100");
    // the card thrown up
    pointer::press(tab.0, tab.1);
    pointer::move_to(tab.0, tab.1 - 40);
    pointer::move_to(tab.0, tab.1 - 400);
    assert!(t.with(|c| c.drag_offset) < -100.0);
    pointer::release(tab.0, tab.1 - 400);
    pump_until(|| !t.is_shown());
    pointer::deinit();
}

#[test]
fn a_click_beside_the_card_closes_it() {
    let t = Test::new(TABS);
    pointer::init();
    pointer::click(3, 700);
    assert!(t.with(|c| c.is_closing()));
    pointer::deinit();
}

#[test]
fn nothing_runs_between_two_readings() {
    let t = Test::new(
        r#"<hgroup name="X" display="X"><feature display="T">
        <text display="${echo x}" refresh="60"/></feature></hgroup>"#,
    );
    let info = t.item("T");
    pump_until(|| t.value(info) == "x");
    t.with(|c| {
        assert!(!c.held);
        assert!(!c.is_animating());
        let next = c.next_reading_ms().unwrap();
        assert!((50_000..=60_000).contains(&next), "{next}");
        c.close();
        assert!(c.held);
    });
}

#[test]
fn every_kind_of_element_is_drawn() {
    let t = Test::new(
        r#"<vgroup role="header"><feature display="Disk"><text display="12"/></feature>
          <feature display="Keys"><button display="Toggle" action="x"/></feature></vgroup>
        <hgroup name="X" display="X">
          <feature display="CPU"><graph display="${echo 90}" history="5"/>
            <text display="hot"/></feature>
          <feature display="Net"><progressbar display="50" min="0" max="100"/></feature>
          <feature display="On"><switch value="1" action_on="a" action_off="b"/></feature>
          <feature display="Off"><switch value="" action_on="a" action_off="b"
            enabled="${true}" disabled_display="Later"/></feature>
          <feature><qrcode display="https://example.org" style="card" text="Scan"
            height="25%"/></feature>
          <feature><player display='${echo "{\"title\":\"Song\",\"artist\":\"Band\",
            \"playing\":true,\"position\":61,\"duration\":180}"}'
            action_previous="a" action_toggle="b" action_next="c"/></feature>
        </hgroup>
        <vgroup role="footer"><feature display="RAM"><progressbar display="7"/></feature>
        </vgroup>"#,
    );
    let shown = |text: &str| t.with(|c| c.texts.contains(text));
    // (only what is on the screen is drawn)
    pump_until(|| {
        window::render();
        t.with(|c| {
            let most = c.layout.max_scroll();
            let next = (c.scroll + 90.0).min(most);
            c.scroll = if c.scroll < most { next } else { 0.0 };
            c.dirty = true;
        });
        shown("Song") && shown("90%")
    });
    for text in [
        "CONTROL CENTER",
        "Disk 12",
        "KEYS",
        "CPU",
        "hot",
        "NET",
        "LATER",
        "OFF",
        "Band",
        "1:01",
        "3:00",
        "RAM 7%",
    ] {
        assert!(shown(text), "{text}");
    }
    // the bars move while it plays
    t.with(|c| {
        assert!(c.is_animating());
        let bars = c.model.items.values().find_map(|i| match &i.kind {
            Kind::Player(p) => Some(p.bars),
            _ => None,
        });
        assert!(bars.unwrap() > 0.0);
    });
}

#[test]
fn a_document_is_told_by_its_name_or_its_start() {
    let kind = document_kind;
    assert_eq!(kind("/a/b.PDF", b""), Some(Document::Pdf));
    assert_eq!(kind("/a.pdf/b", b"%PDF-1.4"), Some(Document::Pdf));
    assert_eq!(kind("/a/b.cbz", b""), Some(Document::Comic));
    assert_eq!(kind("/a/b", b"PK\x03\x04"), Some(Document::Comic));
    assert_eq!(kind("/a/b", b"RIFF1234WEBPVP8 "), Some(Document::Picture));
    assert_eq!(kind("/a/b.log", b"\x89PNG"), Some(Document::Text));
    assert_eq!(kind("/a/b", b"hello"), Some(Document::Text));
    assert_eq!(kind("/a/b", b""), None);
    assert_eq!(
        document_file("http://h/x/manual.pdf?y=1.z"),
        "/tmp/es-controlcenter-doc.pdf"
    );
    assert_eq!(
        document_file("http://h/a.verylong/x"),
        "/tmp/es-controlcenter-doc"
    );
}
