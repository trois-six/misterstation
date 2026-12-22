use super::*;

fn model(xml: &str) -> Model {
    let mut doc = XmlDocument::new();
    assert!(doc.load_string(xml).ok());
    Model::from_document(&doc, &|t| t.replace("Game", "Jeu"), 1000.0)
}

fn row(xml: &str) -> Model {
    model(&format!(
        "<features><feature display=\"Row\">{xml}</feature></features>"
    ))
}

fn only(model: &Model) -> &Item {
    assert_eq!(model.tabs[0].items.len(), 1);
    &model.items[&model.tabs[0].items[0]]
}

fn named(model: &Model, name: &str) -> ItemId {
    model.by_name(name).unwrap()
}

#[test]
fn numbers_are_found_in_texts() {
    assert_eq!(first_number("CPU 12.5% of 3"), Some(12.5));
    assert_eq!(first_number("-5 dB"), Some(-5.0));
    assert_eq!(first_number("a-b 7"), Some(7.0));
    assert_eq!(first_number("none"), None);
    assert_eq!(last_number("batocera-perf set tdp +5"), Some(5.0));
    assert_eq!(last_number("batocera-brightness + 10"), Some(10.0));
    assert_eq!(last_number("up 0"), None);
    assert_eq!(last_number("é"), None);
}

#[test]
fn switches_know_their_words() {
    for on in ["1", " true\n", "ON", "Yes", "enabled"] {
        assert!(is_on(on), "{on}");
    }
    for off in ["", "0", "false", "off", "2"] {
        assert!(!is_on(off), "{off}");
    }
}

#[test]
fn two_buttons_around_a_bar_make_a_slider() {
    let m = row(r#"<button id="less" display="Vol -" action="vol -5"/>
           <progressbar id="bar" display="40" max="90" action_set="vol {value}" labels="Low|Game"/>
           <button display="Vol +" action="vol +5"/>"#);
    let item = only(&m);
    let Kind::Slider(s) = &item.kind else {
        panic!("{item:?}")
    };
    assert_eq!((s.min, s.max, s.step), (0.0, 90.0, 5.0));
    assert_eq!(
        (s.decrease.as_str(), s.increase.as_str()),
        ("vol -5", "vol +5")
    );
    assert_eq!(s.names, ["Low", "Jeu"]);
    assert_eq!((item.caption.as_str(), m.text(item)), ("ROW", "40"));
    assert_eq!(named(&m, "less"), named(&m, "bar"));

    // without a row name, what the buttons have in common
    let m = model(
        r#"<features><hgroup name="x"><button display="Vol -"/><progressbar display="1"/>
           <button display="Vol +"/></hgroup></features>"#,
    );
    assert_eq!(only(&m).label, "Vol");
}

#[test]
fn the_first_control_takes_the_name_of_the_row() {
    let m = row(r#"<button display="Do it" action="x"/>"#);
    let item = only(&m);
    let Kind::Button(b) = &item.kind else {
        panic!("{item:?}")
    };
    assert_eq!(
        (item.label.as_str(), b.sub_caption.as_str()),
        ("Row", "DO IT")
    );

    let m = row(r#"<button display="A"/><button_confirm display="B" action="b"/>"#);
    let labels: Vec<_> = m.items.values().map(|i| i.label.as_str()).collect();
    assert_eq!(labels, ["A", "B"]);
    let Kind::Button(b) = &m.items[&1].kind else {
        panic!()
    };
    let confirm = Some(String::new());
    let command = "b".to_owned();
    assert_eq!(b.press, Press::Run { command, confirm });

    let m = row(r#"<text display="one"/><text display="two"/>"#);
    let captions: Vec<_> = m.items.values().map(|i| i.caption.as_str()).collect();
    assert_eq!(captions, ["ROW", ""]);
}

#[test]
fn choices_take_the_text_as_their_value() {
    let m = row(
        r#"<choice display="Fit" action="fit" afterclick="bcc_refresh"/>
           <choice display="Fill" action="fill" cache="9"/>
           <text id="now" display=" fill "/>"#,
    );
    let item = only(&m);
    let Kind::Cycler(c) = &item.kind else {
        panic!("{item:?}")
    };
    assert!(c.is_static());
    assert_eq!(c.ttl, Duration::from_secs(9));
    assert_eq!(c.position(m.text(item)), Some(1));
    assert_eq!(c.position(""), None);
    assert_eq!(c.choices[0].1.after, "bcc_refresh");
    assert_eq!(m.items[&named(&m, "now")].label, "Row");

    let m = row(r#"<choice_cmd display="${list}" action="set" action_arg="${ids}"/>"#);
    let Kind::Cycler(c) = &only(&m).kind else {
        panic!()
    };
    assert!(!c.is_static());
    assert_eq!(
        (c.names.as_str(), c.arguments.as_str()),
        ("${list}", "${ids}")
    );
}

#[test]
fn conditions_follow_their_texts() {
    let mut m = row(r#"<img id="art" display="/a.png" if="${art}"/>
           <text display="no art" if="!id(art)"/>
           <text display="off" if="!${on}"/>"#);
    let shown = |m: &Model| -> Vec<bool> {
        let ids: Vec<_> = m.tabs[0].items.clone();
        ids.into_iter().map(|i| m.is_visible(i)).collect()
    };
    // (texts first, then images; an unknown text shows nothing)
    assert_eq!(shown(&m), [true, false, false]);
    let binding = |m: &Model, t| m.bindings.iter().position(|b| b.template == t).unwrap();
    let art = binding(&m, "${art}");
    assert!(m.answer(art, "yes".into()).layout);
    assert!(!m.answer(art, "still".into()).layout);
    let on = binding(&m, "${on}");
    m.answer(on, String::new());
    assert_eq!(shown(&m), [false, true, true]);
}

#[test]
fn elements_waiting_for_each_other_end() {
    let m = row(r#"<text id="a" display="a" if="!id(b)"/><text id="b" display="b" if="!id(a)"/>"#);
    let _ = m.is_visible(named(&m, "a"));
    let m = row(r#"<text id="a" display="a" if="id(missing)"/>"#);
    assert!(!m.is_visible(named(&m, "a")));
}

#[test]
fn the_values_of_a_text_wait_for_it() {
    let mut m = row(r#"<text display="${x}" refresh="0.5"/><button enabled="${y}"/>"#);
    let text = m.tabs[0].items[1];
    let b = m.items[&text].value.unwrap();
    assert_eq!(m.bindings[b].refresh_ms, 500);
    assert_eq!(m.bindings[b].ttl, Duration::from_millis(250));
    assert!(!m.is_visible(text));
    m.answer(b, "v".into());
    assert!(m.is_visible(text));
    let button = &m.items[&m.tabs[0].items[0]];
    assert!(!m.is_enabled(button));
    assert_eq!(m.bindings[button.enabled.unwrap()].refresh_ms, 2000);
}

#[test]
fn a_pending_value_drops_the_answer_on_its_way() {
    let mut b = Binding {
        inflight: true,
        ..Binding::default()
    };
    b.show_pending("50");
    assert!(b.stale && b.hold_ms > 0);
    assert_eq!(b.value, "50");
}

#[test]
fn a_gallery_becomes_buttons_after_it() {
    let mut m = row(
        r#"<gallery id="g" display="${es:/states}" action="load {id}" confirm="Sure?"
             afterclick="bcc_close"/><text display="end"/>"#,
    );
    let gallery = named(&m, "g");
    let b = m.items[&gallery].value.unwrap();
    let json = r#"[{"id":3,"title":"Slot 3","subtitle":"now","image":"/3.png"},7,{"id":"a"}]"#;
    let changed = m.answer(b, json.into());
    assert!(changed.layout && changed.removed.is_empty());
    let items = m.tabs[0].items.clone();
    assert_eq!(items.len(), 4);
    assert_eq!(items[1], gallery);
    let tile = &m.items[&items[2]];
    assert_eq!(
        (tile.caption.as_str(), tile.after.as_str()),
        ("SLOT 3", "bcc_close")
    );
    let Kind::Button(button) = &tile.kind else {
        panic!()
    };
    assert_eq!(button.picture.as_deref(), Some("/3.png"));
    let press = Press::Run {
        command: "load 3".into(),
        confirm: Some("Sure?".into()),
    };
    assert_eq!(button.press, press);
    // the same list changes nothing; another one replaces the buttons
    assert_eq!(m.answer(b, json.into()), Changed::default());
    let changed = m.answer(b, "[]".into());
    assert_eq!(changed.removed, items[2..]);
    assert_eq!(m.tabs[0].items, items[..2]);
    assert!(!m.items.contains_key(&items[2]));
}

#[test]
fn a_graph_keeps_each_reading() {
    let mut m = row(r#"<graph display="${cpu}" history="3" max="auto"/><text display="4 cores"/>"#);
    let item = only(&m);
    let b = item.value.unwrap();
    let id = m.tabs[0].items[0];
    for v in ["1", "2", "2", "-", "9 %"] {
        m.answer(b, v.into());
    }
    let Kind::Graph(g) = &m.items[&id].kind else {
        panic!()
    };
    assert_eq!(g.history, [2.0, 2.0, 9.0]);
    assert_eq!((g.max, g.warn), (None, Some(85.0)));
    assert_eq!(m.bindings[b].refresh_ms, 1000);
    assert_eq!(m.bindings[g.detail.unwrap()].value, "4 cores");
    assert_eq!(m.bindings_of(id).count(), 2);
}

#[test]
fn a_track_is_read_from_the_api() {
    let t = Track::parse(
        r#"{"sourceName":"Radio","context":"Jazz","title":"T","artist":"A","album":"B",
           "playing":true,"position":12.7,"duration":200,"cover":"/c"}"#,
    )
    .unwrap();
    assert_eq!(t.source, "RADIO  ·  JAZZ");
    assert_eq!(t.artist, "A  ·  B");
    assert_eq!(
        (t.playing, t.live, t.position, t.duration),
        (true, false, 12, 200)
    );
    assert_eq!(Track::parse("[]"), None);
    assert_eq!(Track::parse(""), None);
}

#[test]
fn a_code_is_made_of_squares() {
    let m = Modules::encode(" https://retroachievements.org/game/1 ");
    assert_eq!((m.size - 17) % 4, 0);
    assert_eq!(m.rows().count(), m.size);
    // the finder pattern of the corner
    assert!(m.rows().next().unwrap()[..7].iter().all(|&d| d));
    assert_eq!(Modules::encode("  "), Modules::default());
    assert_eq!(Modules::default().rows().count(), 0);

    let model = row(r##"<qrcode display="x" height="25%" bg="#102030" style="card" text="t"/>"##);
    let Kind::Qr(qr) = &only(&model).kind else {
        panic!()
    };
    assert_eq!((qr.side, qr.background), (250.0, 0x1020_30FF));
    assert_eq!(qr.card.as_ref().unwrap().text, "t");
    assert!(qr.modules.size > 0);
}

#[test]
fn tabs_show_their_panels() {
    let m = model(
        r#"<features>
             <vgroup role="header"><feature display="Keyboard">
               <button display="Toggle" action="k"/></feature></vgroup>
             <feature><tab display="Game" target="G" if="${game}"/><tab display="Sys" target="S"/></feature>
             <hgroup name="S"><feature><text display="s"/></feature></hgroup>
             <hgroup name="G"><vgroup if="${sub}"><text display="g"/></vgroup></hgroup>
             <vgroup role="footer"><feature display="CPU:"><text display="5"/></feature></vgroup>
           </features>"#,
    );
    let captions: Vec<_> = m.tabs.iter().map(|t| t.caption.as_str()).collect();
    assert_eq!(captions, ["JEU", "SYS"]);
    assert_eq!((m.is_tab_visible(0), m.is_tab_visible(1)), (false, true));
    assert!(!m.is_tab_visible(2));
    let chip = &m.items[&m.header[0]];
    assert_eq!(chip.chip, "KEYBOARD");
    // (the footer keeps the name as written)
    assert_eq!(m.items[&m.footer[0]].label, "CPU:");
    assert_eq!(m.tabs[1].items.len(), 1);
    // a panel's text is read for its tab only
    assert!(
        m.bindings
            .iter()
            .any(|b| b.template == "${sub}" && b.tab == Some(0))
    );
    assert!(
        m.bindings
            .iter()
            .any(|b| b.template == "${game}" && b.tab.is_none())
    );
    assert!(
        m.bindings
            .iter()
            .any(|b| b.template == "5" && b.tab.is_none())
    );
}

#[test]
fn a_file_without_tabs_shows_everything() {
    let m = model(
        r#"<features><hgroup name="b"><text display="2"/></hgroup><hgroup name="a">
             <text display="1"/></hgroup><feature><text display="0"/></feature></features>"#,
    );
    let texts: Vec<_> = m.items.values().map(|i| m.text(i)).collect();
    assert_eq!(texts, ["0", "1", "2"]);
    assert!(m.is_tab_visible(0));
    assert_eq!(model("<other/>").tabs.len(), 1);
}

#[test]
fn a_file_that_cannot_be_read_says_why() {
    assert!(Model::load("/nonexistent.xml", &str::to_owned, 100.0).is_err());
}
