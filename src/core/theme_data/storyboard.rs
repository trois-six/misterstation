//! Storyboards of the `batocera` theme dialect (Batocera's
//! `ThemeStoryboard` / `ThemeAnimation`): animations of an element's
//! properties started on an event (`""` at theme application, `activate`,
//! `deactivate`, `open`, `scroll`...). Parsed into plain data here; the
//! components run them later (an element without a running storyboard
//! costs nothing).

use std::sync::Arc;

use super::binding::{self, Binding};
use super::html_color;
use super::{ElementPropertyType, PropertyTypeMap, element_map};
use crate::core::math::{Vec2, Vec4};
use crate::core::resources::resource_manager;
use crate::core::utils::file_system_util as fs;
use crate::core::utils::pugixml::{self, XmlNode};
use crate::core::utils::string_util;

/// `ThemeAnimation::EasingMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Easing {
    #[default]
    Linear,
    EaseIn,
    EaseInCubic,
    EaseInQuint,
    EaseOut,
    EaseOutCubic,
    EaseOutQuint,
    EaseInOut,
    Bump,
}

impl Easing {
    /// The `mode` / `easingMode` attribute (case-insensitive); unknown
    /// names are linear.
    pub fn from_name(name: &str) -> Self {
        match name.to_ascii_lowercase().as_str() {
            "easein" => Self::EaseIn,
            "easeincubic" => Self::EaseInCubic,
            "easeinquint" => Self::EaseInQuint,
            "easeout" => Self::EaseOut,
            "easeoutcubic" => Self::EaseOutCubic,
            "easeoutquint" => Self::EaseOutQuint,
            "easeinout" => Self::EaseInOut,
            "bump" => Self::Bump,
            _ => Self::Linear,
        }
    }

    /// The eased progress of `t` in `[0, 1]` (`StoryboardAnimator`).
    pub fn apply(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::Linear => t,
            Self::EaseIn => t * t,
            Self::EaseInCubic => t * t * t,
            Self::EaseInQuint => t * t * t * t * t,
            Self::EaseOut => -t * (t - 2.0),
            Self::EaseOutCubic => {
                let t = t - 1.0;
                t * t * t + 1.0
            }
            Self::EaseOutQuint => {
                let t = t - 1.0;
                t * t * t * t * t + 1.0
            }
            Self::EaseInOut => {
                let t = t * 2.0;
                if t < 1.0 {
                    t * t / 2.0
                } else {
                    let t = t - 1.0;
                    -0.5 * (t * (t - 2.0) - 1.0)
                }
            }
            Self::Bump => {
                let t = f64::from(t);
                ((std::f64::consts::PI / 2.0 * t).sin() + (std::f64::consts::PI * t).sin() / 2.0)
                    as f32
            }
        }
    }
}

/// What an animation interpolates (the animated property's type).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnimationKind {
    Float,
    Color,
    Pair,
    Rect,
    String,
    Path,
    Bool,
    /// A `<sound>` played at `begin`.
    Sound,
}

/// A `from` / `to` value.
#[derive(Debug, Clone, PartialEq)]
pub enum AnimationValue {
    Float(f32),
    Color(u32),
    Pair(Vec2),
    Rect(Vec4),
    Str(String),
    Bool(bool),
}

/// `ThemeAnimation`.
#[derive(Debug, Clone, PartialEq)]
pub struct Animation {
    /// The animated property (`opacity`, `pos`, `shader.blur`...; `sound`
    /// for sounds).
    pub property: String,
    pub kind: AnimationKind,
    /// `None`: read from the component when the animation starts.
    pub from: Option<AnimationValue>,
    pub to: Option<AnimationValue>,
    /// Milliseconds.
    pub begin: i32,
    pub duration: i32,
    /// Plays; 0 is forever.
    pub repeat: i32,
    pub auto_reverse: bool,
    pub easing: Easing,
    pub enabled: bool,
    /// `enabled="{binding expression}"`, re-evaluated at each binding pass.
    pub enabled_binding: Option<Arc<Binding>>,
}

impl Default for Animation {
    fn default() -> Self {
        Self {
            property: String::new(),
            kind: AnimationKind::Float,
            from: None,
            to: None,
            begin: 0,
            duration: 0,
            repeat: 1,
            auto_reverse: false,
            easing: Easing::Linear,
            enabled: true,
            enabled_binding: None,
        }
    }
}

impl Animation {
    /// `computeValue`: the value at eased progress `value` between `from`
    /// and `to` (floats, colors, pairs and rects interpolate; strings,
    /// paths, booleans and sounds switch at the end).
    pub fn interpolate(from: &AnimationValue, to: &AnimationValue, value: f32) -> AnimationValue {
        use AnimationValue as V;
        let lerp = |a: f32, b: f32| a * (1.0 - value) + b * value;
        match (from, to) {
            (V::Float(a), V::Float(b)) => V::Float(lerp(*a, *b)),
            (V::Color(a), V::Color(b)) => V::Color(mix_colors(*a, *b, value)),
            (V::Pair(a), V::Pair(b)) => V::Pair(Vec2::new(lerp(a.x, b.x), lerp(a.y, b.y))),
            (V::Rect(a), V::Rect(b)) => V::Rect(Vec4::new(
                lerp(a.x, b.x),
                lerp(a.y, b.y),
                lerp(a.z, b.z),
                lerp(a.w, b.w),
            )),
            _ => {
                if value >= 0.9999 {
                    to.clone()
                } else {
                    from.clone()
                }
            }
        }
    }
}

/// `Renderer::mixColors`: per-channel linear mix of two `0xRRGGBBAA`.
pub fn mix_colors(first: u32, second: u32, percent: f32) -> u32 {
    let channel = |shift: u32| {
        let a = ((first >> shift) & 0xFF) as f32;
        let b = ((second >> shift) & 0xFF) as f32;
        ((a * (1.0 - percent) + b * percent) as u32 & 0xFF) << shift
    };
    channel(24) | channel(16) | channel(8) | channel(0)
}

/// `ThemeStoryboard`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Storyboard {
    /// The event starting it (`""`, `activate`, `deactivate`,
    /// `activateNext`, `activatePrev`, `deactivateNext`, `deactivatePrev`,
    /// `open`, `scroll`, `snapshot` / `staticImage`).
    pub event: String,
    /// Plays; 0 is forever.
    pub repeat: i32,
    /// Milliseconds: where a repetition restarts.
    pub repeat_at: i32,
    pub animations: Vec<Animation>,
}

/// The `repeat` attribute: `forever` / `infinite` is 0, empty / `none` is
/// 1, else a count.
fn parse_repeat(value: &str, default: i32) -> i32 {
    if value == "forever" || value == "infinite" {
        0
    } else if !value.is_empty() && value != "none" {
        string_util::to_integer(value)
    } else {
        default
    }
}

/// `Vector2f::parseString`: one value gives both coordinates.
pub(crate) fn parse_pair_lenient(str: &str) -> Vec2 {
    match str.find(' ') {
        Some(d) => Vec2::new(
            pugixml::as_double(&str[..d]) as f32,
            pugixml::as_double(&str[d..]) as f32,
        ),
        None => {
            let v = pugixml::as_double(str) as f32;
            Vec2::new(v, v)
        }
    }
}

/// `Vector4f::parseString`: 1 value fills the four, 2 give `x y x y`, 4
/// (or the first 4 of more) are used as is, 3 give zero.
pub(crate) fn parse_rect_lenient(str: &str) -> Vec4 {
    let values: Vec<f32> = str
        .split(' ')
        .filter(|s| !s.is_empty())
        .take(4)
        .map(|s| pugixml::as_double(s) as f32)
        .collect();
    match values.as_slice() {
        [a] => Vec4::new(*a, *a, *a, *a),
        [a, b] => Vec4::new(*a, *b, *a, *b),
        [a, b, c, d] => Vec4::new(*a, *b, *c, *d),
        _ => Vec4::default(),
    }
}

impl Storyboard {
    /// `fromXmlNode`: the storyboard of a `<storyboard>` node, `None` when
    /// it has no valid `<animation>` or `<sound>`. `resolve` substitutes
    /// `${}` variables; `type_map` types the animated properties; paths are
    /// relative to `relative_path` (the folder of the theme file).
    ///
    /// Batocera bug fixed: any `repeatAt` made Batocera's storyboard repeat
    /// forever (an assignment in a condition); it only sets the restart
    /// time here.
    pub fn from_xml(
        root: XmlNode<'_>,
        type_map: PropertyTypeMap,
        relative_path: &str,
        resolve: &dyn Fn(&str) -> String,
    ) -> Option<Self> {
        if root.name() != "storyboard" {
            return None;
        }
        fn attr<'a>(node: XmlNode<'a>, name: &str) -> &'a str {
            node.attribute(name).map_or("", |a| a.value())
        }

        // (sized for every <animation> and <sound>: kept for the theme's
        // life, without the spare capacity of a growing vector)
        let count = root
            .children()
            .filter(|n| matches!(n.name(), "animation" | "sound"))
            .count();
        let mut sb = Storyboard {
            event: resolve(attr(root, "event")),
            repeat: 1,
            animations: Vec::with_capacity(count),
            ..Default::default()
        };
        sb.repeat = parse_repeat(&resolve(attr(root, "repeat")), 1);
        let mut repeat_at = resolve(attr(root, "repeatAt"));
        if repeat_at.is_empty() {
            repeat_at = resolve(attr(root, "repeatat"));
        }
        if !repeat_at.is_empty() {
            sb.repeat_at = string_util::to_integer(&repeat_at);
        }

        for node in root.children_named("animation") {
            let prop = attr(node, "property");
            if prop.is_empty() {
                continue;
            }
            let ty = match element_map::find_property(type_map, prop) {
                Some((_, ty)) => ty,
                None if prop.starts_with("shader.") => ElementPropertyType::Float,
                None => {
                    log::warn!("Unknown storyboard property type \"{prop}\"");
                    continue;
                }
            };

            use ElementPropertyType as T;
            let parse = |text: &str| -> AnimationValue {
                let text = resolve(text);
                match ty {
                    T::NormalizedRect | T::ResolutionRect => {
                        AnimationValue::Rect(parse_rect_lenient(&text))
                    }
                    T::NormalizedPair | T::ResolutionPair => {
                        AnimationValue::Pair(parse_pair_lenient(&text))
                    }
                    T::Color => AnimationValue::Color(html_color::parse(&text)),
                    T::Float | T::ResolutionFloat => {
                        AnimationValue::Float(pugixml::as_double(&text) as f32)
                    }
                    T::Path => AnimationValue::Str(fs::resolve_relative_path(
                        &text,
                        relative_path,
                        true,
                        true,
                    )),
                    T::String => AnimationValue::Str(text),
                    T::Boolean => AnimationValue::Bool(super::expr::to_boolean(&text)),
                }
            };
            let kind = match ty {
                T::NormalizedRect | T::ResolutionRect => AnimationKind::Rect,
                T::NormalizedPair | T::ResolutionPair => AnimationKind::Pair,
                T::Color => AnimationKind::Color,
                T::Float | T::ResolutionFloat => AnimationKind::Float,
                T::Path => AnimationKind::Path,
                T::String => AnimationKind::String,
                T::Boolean => AnimationKind::Bool,
            };

            let mut anim = Animation {
                property: prop.to_owned(),
                kind,
                from: node.attribute("from").map(|a| parse(a.value())),
                to: node.attribute("to").map(|a| parse(a.value())),
                ..Default::default()
            };

            let mut mode = "linear";
            for xattr in node.attributes() {
                let value = xattr.value();
                match xattr.name() {
                    "enabled" => {
                        anim.enabled = value == "true" || value == "1";
                        if binding::is_binding(value) {
                            anim.enabled_binding = Some(Arc::new(Binding::new(value, false)));
                        }
                    }
                    "begin" => anim.begin = string_util::to_integer(value),
                    "duration" => anim.duration = string_util::to_integer(value),
                    "repeat" => anim.repeat = parse_repeat(value, anim.repeat),
                    "autoreverse" | "autoReverse" => {
                        anim.auto_reverse = value == "true" || value == "1";
                    }
                    "mode" | "easingMode" => mode = value,
                    _ => {}
                }
            }
            anim.easing = Easing::from_name(mode);
            sb.animations.push(anim);
        }

        for node in root.children_named("sound") {
            let path = resolve(attr(node, "path"));
            if path.is_empty() {
                continue;
            }
            let path = fs::resolve_relative_path(&path, relative_path, true, true);
            if !resource_manager::file_exists(&path) {
                continue;
            }
            let mut sound = Animation {
                property: "sound".to_owned(),
                kind: AnimationKind::Sound,
                to: Some(AnimationValue::Str(path)),
                ..Default::default()
            };
            for xattr in node.attributes() {
                let value = xattr.value();
                match xattr.name() {
                    "begin" | "at" => sound.begin = string_util::to_integer(value),
                    "duration" => sound.duration = string_util::to_integer(value),
                    "repeat" => {
                        // Batocera accepts `forever` but not `infinite` here
                        if value == "forever" {
                            sound.repeat = 0;
                        } else if !value.is_empty() && value != "none" {
                            sound.repeat = string_util::to_integer(value);
                        }
                    }
                    "autoreverse" | "autoReverse" => {
                        sound.auto_reverse = value == "true" || value == "1";
                    }
                    _ => {}
                }
            }
            sb.animations.push(sound);
        }

        (!sb.animations.is_empty()).then_some(sb)
    }

    /// Whether the storyboard never ends.
    #[cfg(test)]
    pub fn is_infinite(&self) -> bool {
        self.repeat == 0 || self.animations.iter().any(|a| a.repeat == 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::utils::pugixml::XmlDocument;

    fn parse(xml: &str) -> Option<Storyboard> {
        let mut doc = XmlDocument::new();
        assert!(doc.load_string(xml).ok());
        let (_, map) = element_map::find_element_type("image").unwrap();
        let node = doc.first_child().unwrap();
        Storyboard::from_xml(node, map, "/theme", &|s: &str| s.replace("${o}", "0.5"))
    }

    #[test]
    fn parses_animations() {
        let sb = parse(
            r##"<storyboard event="activate" repeat="forever" repeatAt="1000">
                <animation property="opacity" from="0" to="${o}" begin="10" duration="350" mode="easeOut" autoReverse="true"/>
                <animation property="pos" to="0.5" duration="200" easingMode="Bump" repeat="infinite"/>
                <animation property="color" from="red" to="#00FF00" enabled="{game:favorite}"/>
                <animation property="clipRect" from="0 0 1 1"/>
                <animation property="path" to="./a.png"/>
                <animation property="flipX" to="true" enabled="0"/>
                <animation property="shader.blur" to="4"/>
                <animation property="nope" to="1"/>
                <animation to="1"/>
            </storyboard>"##,
        )
        .unwrap();
        assert_eq!(sb.event, "activate");
        assert_eq!(sb.repeat, 0);
        assert_eq!(sb.repeat_at, 1000);
        assert_eq!(sb.animations.len(), 7);
        let a = &sb.animations[0];
        assert_eq!(a.kind, AnimationKind::Float);
        assert_eq!(a.from, Some(AnimationValue::Float(0.0)));
        assert_eq!(a.to, Some(AnimationValue::Float(0.5)));
        assert_eq!((a.begin, a.duration, a.repeat), (10, 350, 1));
        assert!(a.auto_reverse);
        assert_eq!(a.easing, Easing::EaseOut);
        let a = &sb.animations[1];
        assert_eq!(a.from, None);
        assert_eq!(a.to, Some(AnimationValue::Pair(Vec2::new(0.5, 0.5))));
        assert_eq!(a.easing, Easing::Bump);
        assert_eq!(a.repeat, 0);
        let a = &sb.animations[2];
        assert_eq!(a.from, Some(AnimationValue::Color(0xFF0000FF)));
        assert_eq!(a.to, Some(AnimationValue::Color(0x00FF00FF)));
        assert!(!a.enabled);
        assert!(a.enabled_binding.is_some());
        assert_eq!(
            sb.animations[3].from,
            Some(AnimationValue::Rect(Vec4::new(0.0, 0.0, 1.0, 1.0)))
        );
        assert_eq!(
            sb.animations[4].to,
            Some(AnimationValue::Str("/theme/a.png".to_owned()))
        );
        assert_eq!(sb.animations[5].to, Some(AnimationValue::Bool(true)));
        assert!(!sb.animations[5].enabled);
        assert_eq!(sb.animations[6].kind, AnimationKind::Float);
        assert!(sb.is_infinite());
    }

    #[test]
    fn repeat_at_alone_does_not_repeat_forever() {
        // Batocera bug fixed
        let sb = parse(
            r#"<storyboard repeatAt="500"><animation property="opacity" to="1"/></storyboard>"#,
        )
        .unwrap();
        assert_eq!(sb.event, "");
        assert_eq!(sb.repeat, 1);
        assert_eq!(sb.repeat_at, 500);
        assert!(!sb.is_infinite());
    }

    #[test]
    fn empty_storyboards_and_missing_sounds() {
        assert!(parse(r#"<storyboard event="x"/>"#).is_none());
        assert!(parse(r#"<storyboard><sound path="/nonexistent/s.wav"/></storyboard>"#).is_none());
        let sb = parse(r#"<storyboard><sound path="/" at="20" repeat="forever"/></storyboard>"#)
            .unwrap();
        assert_eq!(sb.animations[0].kind, AnimationKind::Sound);
        assert_eq!(sb.animations[0].begin, 20);
        assert_eq!(sb.animations[0].repeat, 0);
    }

    #[test]
    fn easing_and_interpolation() {
        assert_eq!(Easing::Linear.apply(0.25), 0.25);
        assert_eq!(Easing::EaseIn.apply(0.5), 0.25);
        assert_eq!(Easing::EaseOut.apply(0.5), 0.75);
        assert_eq!(Easing::EaseInOut.apply(0.25), 0.125);
        assert_eq!(Easing::EaseInOut.apply(1.0), 1.0);
        assert!(Easing::Bump.apply(0.5) > 1.0);
        assert_eq!(Easing::from_name("EASEINCUBIC"), Easing::EaseInCubic);
        assert_eq!(Easing::from_name("unknown"), Easing::Linear);
        assert_eq!(
            Animation::interpolate(
                &AnimationValue::Float(0.0),
                &AnimationValue::Float(2.0),
                0.5
            ),
            AnimationValue::Float(1.0)
        );
        assert_eq!(
            Animation::interpolate(
                &AnimationValue::Color(0x000000FF),
                &AnimationValue::Color(0xFF0000FF),
                0.5
            ),
            AnimationValue::Color(0x7F0000FF)
        );
        let s = |v: &str| AnimationValue::Str(v.to_owned());
        assert_eq!(Animation::interpolate(&s("a"), &s("b"), 0.5), s("a"));
        assert_eq!(Animation::interpolate(&s("a"), &s("b"), 1.0), s("b"));
    }
}
