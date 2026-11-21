//! An image whose path may be an `http://` / `https://` URL.
//!
//! Not an ES file: re-implemented from the behavior of Batocera's
//! `WebImageComponent` (feature A12 of the Batocera inventory), used for
//! RetroAchievements badges, scraper thumbnails and theme previews. A local
//! path is shown like an [`ImageComponent`]; a URL is downloaded the first
//! time the image is drawn on screen, with a busy animation in its place,
//! then shown.
//!
//! Lean redesign: Batocera keeps every downloaded image forever in
//! `~/.emulationstation/tmp/<host>/<path>` by default. Here the download
//! stays in memory unless a cache lifetime is asked
//! ([`with_cache_lifetime`](WebImageComponent::with_cache_lifetime)): no
//! file, folder or `stat` for images shown once.
//!
//! Cost: nothing until a URL is set and drawn; then one HTTP request
//! (thread) per image, one decode, and the busy animation's frames while
//! downloading. Off screen, nothing is downloaded.

use std::rc::Rc;

use super::animated_image_component::{AnimatedImageComponent, AnimationDef, AnimationFrame};
use super::image_component::ImageComponent;
use super::theme_ext::{self, PropValue, ThemeExt, Themed};
use crate::core::gui_component::{
    self, ComponentRef, GuiComponent, GuiComponentBase, apply_theme_base,
};
use crate::core::http_req::{HttpReq, HttpReqOptions, Status};
use crate::core::math::{Transform, Vec2};
use crate::core::renderer;
use crate::core::resources::font::{FONT_PATH_REGULAR, Font, font_size_medium};
use crate::core::theme_data::{ThemeData, ThemeElement};
use crate::core::window;

/// The callback run once a downloaded image is shown.
pub type OnLoaded = Rc<dyn Fn()>;

// BusyComponent's animation
static BUSY_ANIMATION_FRAMES: [AnimationFrame; 4] = [
    AnimationFrame {
        path: ":/busy_0.svg",
        time: 300,
    },
    AnimationFrame {
        path: ":/busy_1.svg",
        time: 300,
    },
    AnimationFrame {
        path: ":/busy_2.svg",
        time: 300,
    },
    AnimationFrame {
        path: ":/busy_3.svg",
        time: 300,
    },
];
const BUSY_ANIMATION_DEF: AnimationDef = AnimationDef {
    frames: &BUSY_ANIMATION_FRAMES,
    r#loop: true,
};

/// The parts of a URL the cache path is made of (Batocera's `url::parse`):
/// lowercase protocol and host, the path up to `?`, the query after it.
#[derive(Debug, Default, PartialEq, Eq)]
struct Url {
    protocol: String,
    host: String,
    path: String,
    query: String,
}

impl Url {
    fn parse(url: &str) -> Self {
        let mut ret = Self::default();
        let Some(prot_end) = url.find("://") else {
            ret.protocol = url.to_ascii_lowercase();
            return ret;
        };
        ret.protocol = url[..prot_end].to_ascii_lowercase();

        let rest = &url[prot_end + 3..];
        let path_start = rest.find('/').unwrap_or(rest.len());
        ret.host = rest[..path_start].to_ascii_lowercase(); // host is icase
        let rest = &rest[path_start..];
        match rest.find('?') {
            Some(query) => {
                ret.path = rest[..query].to_owned();
                ret.query = rest[query + 1..].to_owned();
            }
            None => ret.path = rest.to_owned(),
        }
        ret
    }
}

/// Where a URL is cached: `~/.emulationstation/tmp/<host>/<path>`, plus
/// `-<CRC32 of the query>` when there is a query. `None` when the URL has
/// no host or path (Batocera then keeps the current image).
///
/// Batocera bug fixed: a `..` segment in the URL's path escaped the cache
/// folder (a server could overwrite any file of the user). Such URLs are
/// downloaded to memory instead (`Some("")`).
fn cache_path(url: &str) -> Option<String> {
    let uri = Url::parse(url);
    if uri.host.is_empty() || uri.path.is_empty() {
        return None;
    }

    let path = uri.path.strip_prefix('/').unwrap_or(&uri.path);
    if uri.host.contains("..") || path.split('/').any(|s| s == ".." || s == ".") {
        return Some(String::new());
    }

    let query_crc = if uri.query.is_empty() {
        String::new()
    } else {
        format!("-{:08X}", crc32fast::hash(uri.query.as_bytes()))
    };

    Some(format!(
        "{}/tmp/{}/{}{}",
        crate::core::paths::user_es(),
        uri.host,
        path,
        query_crc
    ))
}

/// Batocera's `Renderer::isVisibleOnScreen` (without the clip stack).
fn is_visible_on_screen(x: f32, y: f32, w: f32, h: f32) -> bool {
    let (sw, sh) = (renderer::get_screen_width(), renderer::get_screen_height());

    if w > 0.0 && x + w <= 0.0 {
        return false;
    }
    if h > 0.0 && y + h <= 0.0 {
        return false;
    }
    if x == sw as f32 || y == sh as f32 {
        return false;
    }

    // rectOverlap on integer rectangles, ranges inclusive
    let (bx, by, bw, bh) = (x as i32, y as i32, w as i32, h as i32);
    let in_range = |v: i32, min: i32, max: i32| v >= min && v <= max;
    let x_overlap = in_range(bx, 0, sw) || in_range(0, bx, bx + bw);
    let y_overlap = in_range(by, 0, sh) || in_range(0, by, by + bh);
    x_overlap && y_overlap
}

/// An image that downloads its URL.
pub struct WebImageComponent {
    image: ImageComponent,

    request: Option<HttpReq>,

    url_to_load: String,
    /// The cache file of the URL being shown, empty in memory mode.
    local_file: String,

    /// Seconds a cached file stays valid, negative for ever, 0 for no
    /// cache (memory only).
    keep_in_cache_duration: f64,

    wait_loaded: bool,
    on_loaded: Option<OnLoaded>,

    busy_anim: Option<AnimatedImageComponent>,
}

impl Default for WebImageComponent {
    fn default() -> Self {
        Self::new()
    }
}

impl WebImageComponent {
    /// An image downloaded to memory, never written to disk.
    pub fn new() -> Self {
        Self::with_cache_lifetime(0.0)
    }

    /// `WebImageComponent(window, keepInCacheDuration)`: downloaded images
    /// are cached on disk and reused for `keep_in_cache_duration` seconds
    /// (negative: for ever); 0 is [`new`](Self::new) (Batocera downloads
    /// to a file it removes again; memory gives the same result).
    pub fn with_cache_lifetime(keep_in_cache_duration: f64) -> Self {
        Self {
            image: ImageComponent::new(),
            request: None,
            url_to_load: String::new(),
            local_file: String::new(),
            keep_in_cache_duration,
            wait_loaded: false,
            on_loaded: None,
            busy_anim: None,
        }
    }

    /// The image (to set its resize, max size, colors...).
    #[cfg(test)]
    pub fn image(&self) -> &ImageComponent {
        &self.image
    }

    /// The image (to set its resize, max size, colors...).
    pub fn image_mut(&mut self) -> &mut ImageComponent {
        &mut self.image
    }

    /// `setOnImageLoaded`: called (deferred, after the frame) once the
    /// image set by [`set_image`](Self::set_image) is shown.
    #[cfg(test)]
    pub fn set_on_image_loaded(&mut self, on_loaded: Option<OnLoaded>) {
        self.on_loaded = on_loaded;
    }

    /// True while a download is in progress or waits to be drawn.
    #[cfg(test)]
    pub fn is_loading(&self) -> bool {
        self.request.is_some() || !self.url_to_load.is_empty()
    }

    /// The cache file of the current URL (empty when downloaded to memory
    /// or for a local path).
    #[cfg(test)]
    pub fn local_file(&self) -> &str {
        &self.local_file
    }

    /// `setImage`: a local path is shown at once; a URL is shown from the
    /// cache when still valid, else downloaded the next time the image is
    /// drawn on screen.
    pub fn set_image(&mut self, path: &str, tile: bool) {
        self.request = None;
        self.busy_anim = None;
        self.url_to_load.clear();

        self.wait_loaded = true;

        if !path.starts_with("http://") && !path.starts_with("https://") {
            self.local_file.clear();
            if path.is_empty() {
                self.image.set_image_texture(None);
            } else {
                self.image.set_image_no_playlist(path, tile);
            }
            return;
        }

        let local_file = if self.keep_in_cache_duration == 0.0 {
            match Url::parse(path) {
                uri if uri.host.is_empty() || uri.path.is_empty() => None,
                _ => Some(String::new()),
            }
        } else {
            cache_path(path)
        };
        let Some(local_file) = local_file else {
            return;
        };

        // one stat: does it exist, and since when
        if !local_file.is_empty()
            && let Ok(metadata) = std::fs::metadata(&local_file)
        {
            let mut keep_loading_local = true;

            if self.keep_in_cache_duration > 0.0 {
                use std::os::unix::fs::MetadataExt;
                let duration = chrono::Utc::now().timestamp() - metadata.ctime();
                if duration as f64 > self.keep_in_cache_duration {
                    keep_loading_local = false;
                    let _ = std::fs::remove_file(&local_file);
                }
            }

            if keep_loading_local {
                self.image.set_image_no_playlist(&local_file, tile);
                self.local_file = local_file;
                return;
            }
        }

        self.url_to_load = path.to_owned();
        self.local_file = local_file;
    }

    /// `resize`: keeps the busy animation over the image.
    fn layout_busy_anim(&mut self) {
        let Some(busy) = &mut self.busy_anim else {
            return;
        };
        let mut size = self.image.base().size();
        if size.x == 0.0 {
            size = self.image.target_size();
        }

        // BusyComponent with no text: the animation, one letter high and
        // square, centered with its spacer
        let letter_height =
            Font::get(font_size_medium() as i32, FONT_PATH_REGULAR).get_letter_height();
        let spacer = 0.01 * renderer::get_screen_width() as f32;
        busy.set_size(letter_height, letter_height);
        busy.set_position(
            (size.x - letter_height - spacer - 4.0) / 2.0,
            (size.y - letter_height) / 2.0,
            0.0,
        );
    }

    /// Starts the download of `url_to_load`.
    fn start_request(&mut self) {
        let mut options = if self.local_file.is_empty() {
            HttpReqOptions::default()
        } else {
            HttpReqOptions {
                create_parent_directories: true,
                // an image: the same limit as one kept in memory
                max_file_size: crate::core::http_req::DEFAULT_MAX_CONTENT_SIZE,
                ..HttpReqOptions::with_output_file(&self.local_file)
            }
        };
        // the end of the download wakes the main loop: `update` shows the
        // image at once, not at the next input
        options.wake_ui_when_done = true;
        self.request = Some(HttpReq::with_options(&self.url_to_load, options));
        self.url_to_load.clear();

        let mut busy = AnimatedImageComponent::new();
        busy.load(&BUSY_ANIMATION_DEF);
        self.busy_anim = Some(busy);
        self.layout_busy_anim();
    }
}

impl GuiComponent for WebImageComponent {
    fn base(&self) -> &GuiComponentBase {
        self.image.base()
    }
    fn base_mut(&mut self) -> &mut GuiComponentBase {
        self.image.base_mut()
    }

    fn get_size(&self) -> Vec2 {
        self.image.get_size()
    }

    fn get_rotation_size(&self) -> Vec2 {
        self.image.get_rotation_size()
    }

    fn on_size_changed(&mut self) {
        self.image.on_size_changed();
        self.layout_busy_anim();
    }

    fn set_opacity(&mut self, opacity: u8) {
        self.image.set_opacity(opacity);
    }

    fn update(&mut self, delta_time: i32) {
        self.image.update(delta_time);

        let Some(request) = &mut self.request else {
            return;
        };

        if let Some(busy) = &mut self.busy_anim {
            busy.update(delta_time);
        }

        let status = request.status();
        if status == Status::InProgress {
            return;
        }

        self.busy_anim = None;
        let request = self.request.take();

        if status == Status::Success {
            if self.local_file.is_empty() {
                if let Some(request) = &request {
                    self.image.set_image_data(request.get_content(), false);
                }
            } else {
                // the download replaced the file only on success
                let local_file = self.local_file.clone();
                self.image.set_image_no_playlist(&local_file, false);
            }
        }
    }

    fn render(&mut self, parent_trans: &Transform) {
        if !self.is_visible() {
            return;
        }

        let trans = *parent_trans * self.get_transform();

        let size = self.image.base().size();
        let x_clip_margin = size.x / 2.0;
        let y_clip_margin = (size.y / 2.0).trunc();
        let t = trans.translation();
        if !is_visible_on_screen(
            t.x - x_clip_margin,
            t.y - y_clip_margin,
            size.x + 2.0 * x_clip_margin,
            size.y + 2.0 * y_clip_margin,
        ) {
            return;
        }

        if self.request.is_none() && !self.url_to_load.is_empty() {
            self.start_request();
        }

        if self.request.is_none()
            && self.wait_loaded
            && self.image.has_image()
            && !self.image.is_async_pending()
        {
            self.wait_loaded = false;
            if let Some(on_loaded) = self.on_loaded.clone() {
                window::defer(move || on_loaded());
            }
        }

        self.image.render(parent_trans);

        if self.request.is_some()
            && let Some(busy) = &mut self.busy_anim
        {
            busy.render(&trans);
        }
    }

    fn on_show(&mut self) {
        self.image.on_show();
    }

    fn on_hide(&mut self) {
        self.image.on_hide();
    }

    /// The `webimage` element of the `batocera` dialect: an image whose
    /// `path` may be a URL.
    fn apply_theme(&mut self, theme: &Rc<ThemeData>, view: &str, element: &str, properties: u32) {
        apply_theme_base(self, theme, view, element, properties);
        let Some(elem) = theme.get_element(view, element, "webimage") else {
            return;
        };
        let scale = self.base().parent_size_or_screen();
        self.apply_element(theme, elem, properties, scale);
        theme_ext::apply_shared(self, theme, elem, properties);
    }
}

impl Themed for WebImageComponent {
    fn theme_ext(&self) -> Option<&ThemeExt> {
        self.image.theme_ext()
    }
    fn theme_ext_slot(&mut self) -> &mut Option<Box<ThemeExt>> {
        self.image.theme_ext_slot()
    }
    fn theme_type(&self) -> &'static str {
        "webimage"
    }
    fn get_property(&self, name: &str) -> Option<PropValue> {
        Themed::get_property(&self.image, name)
    }
    fn set_property(&mut self, name: &str, value: &PropValue) {
        match (name, value) {
            ("path", PropValue::Str(url)) => self.set_image(url, false),
            _ => Themed::set_property(&mut self.image, name, value),
        }
    }
    fn apply_element(
        &mut self,
        theme: &Rc<ThemeData>,
        elem: &ThemeElement,
        properties: u32,
        scale: Vec2,
    ) {
        // the path is a URL (a STRING): not set as an image file
        self.image.apply_theme_element(
            theme,
            elem,
            properties & !crate::core::theme_data::theme_flags::PATH,
            scale,
        );
        if properties & crate::core::theme_data::theme_flags::PATH != 0 && elem.has("path") {
            let url = elem.get_string("path");
            if !url.starts_with('{') {
                let url = url.to_owned();
                self.set_image(&url, false);
            }
        }
    }
}

fn make_extra() -> ComponentRef {
    gui_component::make(WebImageComponent::new())
}

/// Registers `webimage` (Batocera's `WebImageComponent` extras).
pub fn register_theme_extra() {
    theme_ext::register_kind::<WebImageComponent>("webimage", make_extra);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::components::test_util;
    use crate::core::math::Vec3;
    use crate::core::utils::file_system_util;
    use std::cell::Cell;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::time::{Duration, Instant};

    fn pos(x: f32, y: f32) -> Vec3 {
        Vec3::new(x, y, 0.0)
    }

    /// A 2x1 PNG.
    fn png() -> Vec<u8> {
        let mut out = Vec::new();
        let img = image::RgbaImage::from_raw(2, 1, vec![255, 0, 0, 255, 0, 255, 0, 255]).unwrap();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    /// Serves `/img.png` and 404 elsewhere; one message per request.
    fn server() -> (String, std::sync::mpsc::Receiver<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let png = png();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut request = String::new();
                reader.read_line(&mut request).unwrap();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                }
                let _ = tx.send(());
                let path = request.split(' ').nth(1).unwrap_or("/");
                let (status, body) = if path.starts_with("/img.png") {
                    ("200 OK", png.clone())
                } else {
                    ("404 Not Found", b"missing".to_vec())
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        (format!("http://127.0.0.1:{}", addr.port()), rx)
    }

    fn pump(c: &mut WebImageComponent) {
        assert!(
            crate::test_support::wait_until(crate::test_support::WAIT, || {
                if c.request.is_none() {
                    return true;
                }
                c.update(16);
                false
            }),
            "the download did not end"
        );
    }

    #[test]
    fn url_parsing_and_cache_paths() {
        let _lock = crate::core::test_lock::lock();
        assert_eq!(
            Url::parse("HTTPS://Media.Example.COM/a/B.png?x=1&y=2"),
            Url {
                protocol: "https".into(),
                host: "media.example.com".into(),
                path: "/a/B.png".into(),
                query: "x=1&y=2".into(),
            }
        );
        assert_eq!(Url::parse("nothing").host, "");
        assert_eq!(Url::parse("http://host").path, "");

        let home = file_system_util::get_home_path();
        assert_eq!(
            cache_path("https://Media.Example.com/a/B.png").as_deref(),
            Some(format!("{home}/.emulationstation/tmp/media.example.com/a/B.png").as_str())
        );
        // zlib's CRC-32 of the query, 8 uppercase hex digits
        assert_eq!(
            cache_path("http://h/i.png?123456789").as_deref(),
            Some(format!("{home}/.emulationstation/tmp/h/i.png-CBF43926").as_str())
        );
        assert_eq!(cache_path("http://host"), None);
        assert_eq!(cache_path("http:///x"), None);
        // never outside the cache folder
        assert_eq!(cache_path("http://h/a/../../x").as_deref(), Some(""));
        assert_eq!(cache_path("http://h/./x").as_deref(), Some(""));
    }

    #[test]
    fn visibility() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        assert!(is_visible_on_screen(0.0, 0.0, 10.0, 10.0));
        assert!(is_visible_on_screen(-5.0, -5.0, 10.0, 10.0));
        assert!(!is_visible_on_screen(-10.0, 0.0, 10.0, 10.0));
        assert!(!is_visible_on_screen(0.0, -10.0, 10.0, 10.0));
        assert!(!is_visible_on_screen(1280.0, 0.0, 10.0, 10.0));
        assert!(!is_visible_on_screen(1300.0, 0.0, 10.0, 10.0));
        assert!(!is_visible_on_screen(0.0, 800.0, 10.0, 10.0));
        assert!(is_visible_on_screen(1279.0, 719.0, 10.0, 10.0));
    }

    #[test]
    fn local_paths_are_plain_images() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let mut c = WebImageComponent::new();
        c.set_image(":/frame.png", false);
        assert!(c.image().has_image());
        assert!(!c.is_loading());
        assert_eq!(c.local_file(), "");
        c.set_image("", false);
        assert!(!c.image().has_image());
    }

    #[test]
    fn urls_download_to_memory_when_drawn_on_screen() {
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        let (base, requests) = server();
        let loaded = Rc::new(Cell::new(0));

        let mut c = WebImageComponent::new();
        c.set_size(100.0, 50.0);
        let l = loaded.clone();
        c.set_on_image_loaded(Some(Rc::new(move || l.set(l.get() + 1))));
        c.set_image(&format!("{base}/img.png"), false);
        assert!(c.is_loading());
        // nothing happens before it is drawn
        c.update(16);
        assert!(c.request.is_none());
        assert!(requests.try_recv().is_err());

        // off screen: still nothing
        let mut off = Transform::IDENTITY;
        off.translate(pos(2000.0, 0.0));
        c.render(&off);
        assert!(c.request.is_none());

        c.render(&Transform::IDENTITY);
        assert!(c.request.is_some());
        assert!(c.busy_anim.is_some());
        let busy = c.busy_anim.as_ref().unwrap();
        let letter = Font::get(font_size_medium() as i32, FONT_PATH_REGULAR).get_letter_height();
        assert_eq!(busy.get_size(), Vec2::new(letter, letter));
        assert_eq!(
            busy.get_position(),
            pos((100.0 - letter - 12.8 - 4.0) / 2.0, (50.0 - letter) / 2.0)
        );
        pump(&mut c);
        assert!(c.busy_anim.is_none());
        assert!(!c.is_loading());
        assert!(c.image().has_image());
        assert_eq!(c.image().get_texture_size().x, 2);
        // memory only
        assert_eq!(c.local_file(), "");

        // the callback once shown, after the frame
        c.render(&Transform::IDENTITY);
        assert_eq!(loaded.get(), 0);
        window::flush_deferred();
        assert_eq!(loaded.get(), 1);
        c.render(&Transform::IDENTITY);
        window::flush_deferred();
        assert_eq!(loaded.get(), 1);

        // a failed download keeps the previous image
        c.set_image(&format!("{base}/missing.png"), false);
        c.render(&Transform::IDENTITY);
        pump(&mut c);
        assert_eq!(c.image().get_texture_size().x, 2);
    }

    /// The end of a download ends the main loop's wait for events.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_finished_download_wakes_the_main_loop() {
        use crate::core::{power_saver, settings};
        let _lock = crate::core::test_lock::lock();
        test_util::screen();
        settings::set_string("PowerSaverMode", "default");
        power_saver::init();
        power_saver::enable_refresh_events();
        // a wake-up left by another test, as the main loop takes it: the
        // descriptor, then the event (the other order could drain the
        // wake-up of an event pushed in between, leaving it pending: the
        // next pushes would then be coalesced without waking anything)
        while power_saver::take_refresh_wake() {}
        while power_saver::take_refresh_event() {}
        let (base, _requests) = server();

        let mut c = WebImageComponent::new();
        c.set_size(10.0, 10.0);
        c.set_image(&format!("{base}/img.png"), false);
        c.render(&Transform::IDENTITY);
        assert!(c.request.is_some());
        // the main loop's wait, as the evdev backend does it (the refresh
        // event is process-wide: the workers of tests running in parallel
        // may wake it first, and their frames do not take it as the test
        // lock is held here)
        let start = Instant::now();
        while c.request.is_some() {
            assert!(start.elapsed() < crate::test_support::WAIT, "woken");
            let fd = power_saver::refresh_eventfd().unwrap();
            assert!(crate::core::sys::poll_in(fd, 30_000).unwrap(), "woken");
            // the backend reports the wake-up, draining the descriptor
            // (only this test can), then the frame takes the event (taken
            // already when another thread's push signalled the descriptor
            // after the previous frame took its flag)
            assert!(power_saver::take_refresh_wake());
            power_saver::take_refresh_event();
            // the woken frame shows the image
            c.update(16);
        }
        assert!(c.image().has_image());
    }

    #[test]
    fn cached_urls_are_reused_until_they_expire() {
        let home = crate::test_support::TempHome::new();
        test_util::screen();
        let (base, requests) = server();
        let url = format!("{base}/img.png?v=1");

        let mut c = WebImageComponent::with_cache_lifetime(-1.0);
        c.set_size(10.0, 10.0);
        c.set_image(&url, false);
        let local = c.local_file().to_owned();
        assert!(local.starts_with(home.path().to_str().unwrap()));
        assert!(local.contains("/.emulationstation/tmp/127.0.0.1:"));
        c.render(&Transform::IDENTITY);
        pump(&mut c);
        assert!(c.image().has_image());
        assert_eq!(std::fs::read(&local).unwrap(), png());
        requests.recv().unwrap();

        // for ever: reused without a request
        let mut c = WebImageComponent::with_cache_lifetime(-1.0);
        c.set_image(&url, false);
        assert!(!c.is_loading());
        assert!(c.image().has_image());

        // a lifetime not reached yet: reused too
        let mut c = WebImageComponent::with_cache_lifetime(3600.0);
        c.set_image(&url, false);
        assert!(!c.is_loading());

        // expired: removed and downloaded again
        let mut c = WebImageComponent::with_cache_lifetime(1e-9);
        std::thread::sleep(Duration::from_millis(1100));
        c.set_size(10.0, 10.0);
        c.set_image(&url, false);
        assert!(c.is_loading());
        assert!(!std::path::Path::new(&local).exists());
        c.render(&Transform::IDENTITY);
        pump(&mut c);
        requests.recv().unwrap();
        assert_eq!(std::fs::read(&local).unwrap(), png());
    }
}
