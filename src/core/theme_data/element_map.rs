//! The element map of the `batocera` theme dialect: ES's
//! [`ELEMENT_MAP`](super::ELEMENT_MAP) extended with Batocera's element
//! types and properties.
//!
//! Every property ES knows keeps ES's type (so `<resolution>` and ES's
//! value parsing apply to it in both dialects). Batocera's new properties
//! keep Batocera's types, except the geometry ones ES types with the theme
//! resolution (`pos`, `size`, `maxSize`, `minSize`, `fontSize`), which use
//! ES's resolution types everywhere so a theme mixing both stays coherent
//! (without `<resolution>` they are the same values).

use super::ElementPropertyType::{
    self, Boolean as BOOLEAN, Color as COLOR, Float as FLOAT, NormalizedPair as NORMALIZED_PAIR,
    NormalizedRect as NORMALIZED_RECT, Path as PATH, ResolutionFloat as RESOLUTION_FLOAT,
    ResolutionPair as RESOLUTION_PAIR, ResolutionRect as RESOLUTION_RECT, String as STRING,
};
use super::PropertyTypeMap;

/// Batocera's `sSupportedViews`.
pub const SUPPORTED_VIEWS: &[&str] = &[
    "system",
    "basic",
    "detailed",
    "grid",
    "video",
    "gamecarousel",
    "menu",
    "screen",
    "splash",
    // the card of Batocera's control center (never on a MiSTer)
    #[cfg(not(feature = "mister-system"))]
    "controlcenter",
];

/// Batocera's `sSupportedFeatures`.
pub const SUPPORTED_FEATURES: &[&str] = &[
    "video",
    "carousel",
    "gamecarousel",
    "z-index",
    "visible",
    "manufacturer",
];

/// Batocera's `sSupportedItemTemplate`: the element types accepting an
/// `<itemTemplate>`.
pub const SUPPORTED_ITEM_TEMPLATE: &[&str] = &["imagegrid", "carousel", "gamecarousel", "textlist"];

/// The elements parsed as a template (a `control` tree).
const TEMPLATES: &[&str] = &["itemTemplate", "groupTemplate"];

/// The template `child` of an element of type `type_name`: an
/// `<itemTemplate>` of the types above, a `<groupTemplate>` (upstream
/// c61a936c, 01b525d3: a group's header) of an `imagegrid` or a
/// `textlist`.
#[must_use]
pub fn find_template(type_name: &str, child: &str) -> Option<&'static str> {
    let supported = match child {
        "itemTemplate" => SUPPORTED_ITEM_TEMPLATE.contains(&type_name),
        "groupTemplate" => matches!(type_name, "imagegrid" | "textlist"),
        _ => false,
    };
    TEMPLATES.iter().copied().find(|t| supported && *t == child)
}

/// Batocera's `_autoExtraTypes`: types that are extras without
/// `extra="true"`.
pub const AUTO_EXTRA_TYPES: &[&str] = &[
    "stackpanel",
    "container",
    "screenshader",
    "clock",
    "networkIcon",
    "webimage",
    "batteryText",
    "batteryIcon",
    "rectangle",
];

/// Batocera's `sBaseClasses`: a type also accepts the properties of its
/// base type.
pub const BASE_CLASSES: &[(&str, &str)] = &[
    ("clock", "text"),
    ("batteryText", "text"),
    ("batteryIcon", "image"),
    ("networkIcon", "image"),
    ("webimage", "image"),
];

/// The element types of shader children (`<shader>`, and `<menuShader>` /
/// `<fadeShader>` in a `menuBackground`), whose properties are free-form
/// uniforms.
pub const SHADER_TYPES: &[&str] = &["shader", "screenshader", "menuShader", "fadeShader"];

/// The element map of the `batocera` dialect (Batocera's `sElementMap`,
/// with ES's types for ES's properties).
pub const ELEMENT_MAP: &[(&str, PropertyTypeMap)] = &[
    ("splash", &[("backgroundColor", COLOR)]),
    (
        // Using "control" in a theme does not create an object: it changes
        // common properties of the element it overrides, keeping its type
        "control",
        &[
            ("pos", RESOLUTION_PAIR),
            ("size", RESOLUTION_PAIR),
            ("x", FLOAT),
            ("y", FLOAT),
            ("h", FLOAT),
            ("w", FLOAT),
            ("scale", FLOAT),
            ("scaleOrigin", NORMALIZED_PAIR),
            ("rotation", FLOAT),
            ("rotationOrigin", NORMALIZED_PAIR),
            ("opacity", FLOAT),
            ("zIndex", FLOAT),
            ("visible", BOOLEAN),
            ("offset", NORMALIZED_PAIR),
            ("offsetX", FLOAT),
            ("offsetY", FLOAT),
            ("clipChildren", BOOLEAN),
            ("clipRect", NORMALIZED_RECT),
        ],
    ),
    (
        "stackpanel",
        &[
            ("pos", RESOLUTION_PAIR),
            ("size", RESOLUTION_PAIR),
            ("x", FLOAT),
            ("y", FLOAT),
            ("h", FLOAT),
            ("w", FLOAT),
            ("orientation", STRING),
            ("reverse", BOOLEAN),
            ("separator", FLOAT),
            ("opacity", FLOAT),
            ("visible", BOOLEAN),
            ("clipChildren", BOOLEAN),
            ("zIndex", FLOAT),
        ],
    ),
    (
        "rectangle",
        &[
            ("pos", RESOLUTION_PAIR),
            ("size", RESOLUTION_PAIR),
            ("x", FLOAT),
            ("y", FLOAT),
            ("h", FLOAT),
            ("w", FLOAT),
            ("color", COLOR),
            ("borderColor", COLOR),
            ("borderSize", FLOAT),
            ("roundCorners", FLOAT),
            ("opacity", FLOAT),
            ("visible", BOOLEAN),
            ("padding", NORMALIZED_RECT),
            ("clipChildren", BOOLEAN),
            ("zIndex", FLOAT),
        ],
    ),
    (
        "screenshader",
        &[
            ("path", PATH),
            ("pos", RESOLUTION_PAIR),
            ("size", RESOLUTION_PAIR),
            ("visible", BOOLEAN),
            ("clipRect", NORMALIZED_RECT),
            ("zIndex", FLOAT),
        ],
    ),
    ("shader", &[]),
    (
        "image",
        &[
            // ES
            ("pos", RESOLUTION_PAIR),
            ("size", RESOLUTION_PAIR),
            ("maxSize", RESOLUTION_PAIR),
            ("origin", NORMALIZED_PAIR),
            ("rotation", FLOAT),
            ("rotationOrigin", NORMALIZED_PAIR),
            ("path", PATH),
            ("default", PATH),
            ("tile", BOOLEAN),
            ("color", COLOR),
            ("colorEnd", COLOR),
            ("gradientType", STRING),
            ("visible", BOOLEAN),
            ("zIndex", FLOAT),
            // Batocera
            ("x", FLOAT),
            ("y", FLOAT),
            ("h", FLOAT),
            ("w", FLOAT),
            ("scale", FLOAT),
            ("scaleOrigin", NORMALIZED_PAIR),
            ("padding", NORMALIZED_RECT),
            ("offset", NORMALIZED_PAIR),
            ("offsetX", FLOAT),
            ("offsetY", FLOAT),
            ("clipRect", NORMALIZED_RECT),
            ("minSize", RESOLUTION_PAIR),
            ("reflexion", NORMALIZED_PAIR),
            ("reflexionOnFrame", BOOLEAN),
            ("horizontalAlignment", STRING),
            ("verticalAlignment", STRING),
            ("roundCorners", FLOAT),
            ("opacity", FLOAT),
            ("saturation", FLOAT),
            ("flipX", BOOLEAN),
            ("flipY", BOOLEAN),
            ("autoFade", BOOLEAN),
            ("onclick", STRING),
            ("linearSmooth", BOOLEAN),
            ("shared", BOOLEAN),
        ],
    ),
    (
        "imagegrid",
        &[
            // ES
            ("pos", RESOLUTION_PAIR),
            ("size", RESOLUTION_PAIR),
            ("margin", RESOLUTION_PAIR),
            ("padding", RESOLUTION_RECT),
            ("autoLayout", NORMALIZED_PAIR),
            ("autoLayoutSelectedZoom", FLOAT),
            ("gameImage", PATH),
            ("folderImage", PATH),
            ("imageSource", STRING),
            ("scrollDirection", STRING),
            // Batocera types it STRING (`true`, `partial`, else false): the
            // `batocera` dialect also keeps the text in the string slot
            ("centerSelection", BOOLEAN),
            ("scrollLoop", BOOLEAN),
            ("animate", BOOLEAN),
            ("zIndex", FLOAT),
            ("scrollSound", PATH),
            // Batocera
            ("x", FLOAT),
            ("y", FLOAT),
            ("h", FLOAT),
            ("w", FLOAT),
            ("scale", FLOAT),
            ("scaleOrigin", NORMALIZED_PAIR),
            ("opacity", FLOAT),
            ("cellProportion", FLOAT),
            ("animateSelection", BOOLEAN),
            ("logoBackgroundImage", PATH),
            ("showVideoAtDelay", FLOAT),
            ("scrollbarColor", COLOR),
            ("scrollbarSize", FLOAT),
            ("scrollbarCorner", FLOAT),
            ("scrollbarAlignment", STRING),
            // Batocera's groups (upstream 03b7455a, dcb152c7)
            ("groupBy", STRING),
            ("groupHeight", FLOAT),
            ("groupSpacing", FLOAT),
            ("groupBands", BOOLEAN),
            ("groupsAtStart", STRING),
            ("groupsAtEnd", STRING),
            ("sortBy", STRING),
            ("sortDescending", BOOLEAN),
        ],
    ),
    (
        "gridtile",
        &[
            // ES
            ("size", RESOLUTION_PAIR),
            ("padding", RESOLUTION_PAIR),
            ("imageColor", COLOR),
            ("backgroundImage", PATH),
            ("backgroundCornerSize", RESOLUTION_PAIR),
            ("backgroundColor", COLOR),
            ("backgroundCenterColor", COLOR),
            ("backgroundEdgeColor", COLOR),
            // Batocera
            ("selectionMode", STRING),
            ("imageSizeMode", STRING),
            ("reflexion", NORMALIZED_PAIR),
        ],
    ),
    ("clock", &[]),
    (
        "networkIcon",
        &[("networkIcon", PATH), ("planemodeIcon", PATH)],
    ),
    ("webimage", &[("path", STRING)]),
    ("batteryText", &[]),
    (
        "batteryIcon",
        &[
            ("incharge", PATH),
            ("full", PATH),
            ("at75", PATH),
            ("at50", PATH),
            ("at25", PATH),
            ("empty", PATH),
        ],
    ),
    (
        "text",
        &[
            // ES
            ("pos", RESOLUTION_PAIR),
            ("size", RESOLUTION_PAIR),
            ("origin", NORMALIZED_PAIR),
            ("rotation", FLOAT),
            ("rotationOrigin", NORMALIZED_PAIR),
            ("text", STRING),
            ("backgroundColor", COLOR),
            ("fontPath", PATH),
            ("fontSize", RESOLUTION_FLOAT),
            ("color", COLOR),
            ("alignment", STRING),
            ("forceUppercase", BOOLEAN),
            ("lineSpacing", FLOAT),
            ("value", STRING),
            ("visible", BOOLEAN),
            ("zIndex", FLOAT),
            // Batocera
            ("offset", NORMALIZED_PAIR),
            ("offsetX", FLOAT),
            ("offsetY", FLOAT),
            ("clipRect", NORMALIZED_RECT),
            ("x", FLOAT),
            ("y", FLOAT),
            ("h", FLOAT),
            ("w", FLOAT),
            ("scale", FLOAT),
            ("scaleOrigin", NORMALIZED_PAIR),
            ("opacity", FLOAT),
            ("emptyTextDefaults", BOOLEAN),
            ("extraTextColor", COLOR),
            ("verticalAlignment", STRING),
            ("reflexion", NORMALIZED_PAIR),
            ("reflexionOnFrame", BOOLEAN),
            ("glowColor", COLOR),
            ("glowSize", FLOAT),
            ("glowOffset", NORMALIZED_PAIR),
            ("multiLine", STRING),
            ("singleLineScroll", BOOLEAN),
            ("autoScroll", STRING),
            ("autoScrollDelay", FLOAT),
            ("autoScrollSpeed", FLOAT),
            ("padding", NORMALIZED_RECT),
            ("onclick", STRING),
        ],
    ),
    (
        "textlist",
        &[
            // ES
            ("pos", RESOLUTION_PAIR),
            ("size", RESOLUTION_PAIR),
            ("origin", NORMALIZED_PAIR),
            ("selectorHeight", RESOLUTION_FLOAT),
            ("selectorOffsetY", RESOLUTION_FLOAT),
            ("selectorColor", COLOR),
            ("selectorColorEnd", COLOR),
            ("selectorGradientType", STRING),
            ("selectorImagePath", PATH),
            ("selectorImageTile", BOOLEAN),
            ("selectedColor", COLOR),
            ("primaryColor", COLOR),
            ("secondaryColor", COLOR),
            ("fontPath", PATH),
            ("fontSize", RESOLUTION_FLOAT),
            ("scrollSound", PATH),
            ("alignment", STRING),
            ("horizontalMargin", RESOLUTION_FLOAT),
            ("forceUppercase", BOOLEAN),
            ("lineSpacing", FLOAT),
            ("favoriteIconPath", PATH),
            ("favoriteIconColor", COLOR),
            ("zIndex", FLOAT),
            // Batocera
            ("x", FLOAT),
            ("y", FLOAT),
            ("h", FLOAT),
            ("w", FLOAT),
            ("scale", FLOAT),
            ("scaleOrigin", NORMALIZED_PAIR),
            ("opacity", FLOAT),
            ("rotation", FLOAT),
            ("rotationOrigin", NORMALIZED_PAIR),
            ("lines", FLOAT),
            ("scrollbarColor", COLOR),
            ("scrollbarSize", FLOAT),
            ("scrollbarCorner", FLOAT),
            ("scrollbarAlignment", STRING),
            ("glowColor", COLOR),
            ("glowSize", FLOAT),
            ("glowOffset", NORMALIZED_PAIR),
            ("extraTextColor", COLOR),
            ("extraTextSelectedColor", COLOR),
            // Batocera's groups (upstream 01b525d3)
            ("groupBy", STRING),
            ("groupHeight", FLOAT),
            ("groupSpacing", FLOAT),
            ("groupsAtStart", STRING),
            ("groupsAtEnd", STRING),
            ("sortBy", STRING),
            ("sortDescending", BOOLEAN),
        ],
    ),
    (
        "container",
        &[
            // ES
            ("pos", RESOLUTION_PAIR),
            ("size", RESOLUTION_PAIR),
            ("origin", NORMALIZED_PAIR),
            ("visible", BOOLEAN),
            ("zIndex", FLOAT),
            // Batocera
            ("x", FLOAT),
            ("y", FLOAT),
            ("h", FLOAT),
            ("w", FLOAT),
            ("scale", FLOAT),
            ("opacity", FLOAT),
            ("clipChildren", BOOLEAN),
            ("scaleOrigin", NORMALIZED_PAIR),
            ("padding", NORMALIZED_RECT),
        ],
    ),
    (
        "ninepatch",
        &[
            // ES
            ("pos", RESOLUTION_PAIR),
            ("size", RESOLUTION_PAIR),
            ("path", PATH),
            ("visible", BOOLEAN),
            ("zIndex", FLOAT),
            // Batocera
            ("x", FLOAT),
            ("y", FLOAT),
            ("h", FLOAT),
            ("w", FLOAT),
            ("scale", FLOAT),
            ("scaleOrigin", NORMALIZED_PAIR),
            ("opacity", FLOAT),
            ("rotation", FLOAT),
            ("rotationOrigin", NORMALIZED_PAIR),
            ("padding", NORMALIZED_RECT),
            ("color", COLOR),
            ("cornerSize", NORMALIZED_PAIR),
            ("centerColor", COLOR),
            ("edgeColor", COLOR),
            ("animateColor", COLOR),
            ("animateColorTime", FLOAT),
        ],
    ),
    (
        "datetime",
        &[
            // ES
            ("pos", RESOLUTION_PAIR),
            ("size", RESOLUTION_PAIR),
            ("origin", NORMALIZED_PAIR),
            ("rotation", FLOAT),
            ("rotationOrigin", NORMALIZED_PAIR),
            ("backgroundColor", COLOR),
            ("fontPath", PATH),
            ("fontSize", RESOLUTION_FLOAT),
            ("color", COLOR),
            ("alignment", STRING),
            ("forceUppercase", BOOLEAN),
            ("lineSpacing", FLOAT),
            ("value", STRING),
            ("format", STRING),
            ("displayRelative", BOOLEAN),
            ("visible", BOOLEAN),
            ("zIndex", FLOAT),
            // Batocera
            ("x", FLOAT),
            ("y", FLOAT),
            ("h", FLOAT),
            ("w", FLOAT),
            ("scale", FLOAT),
            ("scaleOrigin", NORMALIZED_PAIR),
            ("opacity", FLOAT),
        ],
    ),
    (
        "rating",
        &[
            // ES
            ("pos", RESOLUTION_PAIR),
            ("size", RESOLUTION_PAIR),
            ("origin", NORMALIZED_PAIR),
            ("rotation", FLOAT),
            ("rotationOrigin", NORMALIZED_PAIR),
            ("color", COLOR),
            ("filledPath", PATH),
            ("unfilledPath", PATH),
            ("visible", BOOLEAN),
            ("zIndex", FLOAT),
            // Batocera
            ("offset", NORMALIZED_PAIR),
            ("offsetX", FLOAT),
            ("offsetY", FLOAT),
            ("clipRect", NORMALIZED_RECT),
            ("x", FLOAT),
            ("y", FLOAT),
            ("h", FLOAT),
            ("w", FLOAT),
            ("scale", FLOAT),
            ("scaleOrigin", NORMALIZED_PAIR),
            ("opacity", FLOAT),
            ("value", FLOAT),
            ("padding", NORMALIZED_RECT),
            ("unfilledColor", COLOR),
            ("horizontalAlignment", STRING),
        ],
    ),
    ("sound", &[("path", PATH)]),
    ("gameextras", &[("path", PATH)]),
    (
        "controllerActivity",
        &[
            ("pos", RESOLUTION_PAIR),
            ("size", RESOLUTION_PAIR),
            ("itemSpacing", FLOAT),
            ("horizontalAlignment", STRING),
            ("imagePath", PATH),
            ("gunPath", PATH),
            ("wheelPath", PATH),
            ("color", COLOR),
            ("activityColor", COLOR),
            ("hotkeyColor", COLOR),
            ("networkIcon", PATH),
            ("planemodeIcon", PATH),
            ("incharge", PATH),
            ("full", PATH),
            ("at75", PATH),
            ("at50", PATH),
            ("at25", PATH),
            ("empty", PATH),
            ("visible", BOOLEAN),
            ("zIndex", FLOAT),
        ],
    ),
    (
        "batteryIndicator",
        &[
            ("pos", RESOLUTION_PAIR),
            ("size", RESOLUTION_PAIR),
            ("itemSpacing", FLOAT),
            ("horizontalAlignment", STRING),
            ("imagePath", PATH),
            ("color", COLOR),
            ("activityColor", COLOR),
            ("hotkeyColor", COLOR),
            ("networkIcon", PATH),
            ("planemodeIcon", PATH),
            ("incharge", PATH),
            ("full", PATH),
            ("at75", PATH),
            ("at50", PATH),
            ("at25", PATH),
            ("empty", PATH),
            ("visible", BOOLEAN),
            ("zIndex", FLOAT),
        ],
    ),
    (
        "helpsystem",
        &[
            // ES
            ("pos", RESOLUTION_PAIR),
            ("origin", NORMALIZED_PAIR),
            ("textColor", COLOR),
            ("iconColor", COLOR),
            ("fontPath", PATH),
            ("fontSize", RESOLUTION_FLOAT),
            // Batocera
            ("glowColor", COLOR),
            ("glowSize", FLOAT),
            ("glowOffset", NORMALIZED_PAIR),
            ("iconUpDown", PATH),
            ("iconLeftRight", PATH),
            ("iconUpDownLeftRight", PATH),
            ("iconA", PATH),
            ("iconB", PATH),
            ("iconX", PATH),
            ("iconY", PATH),
            ("iconL", PATH),
            ("iconR", PATH),
            ("iconStart", PATH),
            ("iconSelect", PATH),
            ("iconF1", PATH),
        ],
    ),
    (
        "video",
        &[
            // ES
            ("pos", RESOLUTION_PAIR),
            ("size", RESOLUTION_PAIR),
            ("maxSize", RESOLUTION_PAIR),
            ("origin", NORMALIZED_PAIR),
            ("rotation", FLOAT),
            ("rotationOrigin", NORMALIZED_PAIR),
            ("default", PATH),
            ("delay", FLOAT),
            ("visible", BOOLEAN),
            ("zIndex", FLOAT),
            ("showSnapshotNoVideo", BOOLEAN),
            ("showSnapshotDelay", BOOLEAN),
            // Batocera
            ("x", FLOAT),
            ("y", FLOAT),
            ("h", FLOAT),
            ("w", FLOAT),
            ("offset", NORMALIZED_PAIR),
            ("offsetX", FLOAT),
            ("offsetY", FLOAT),
            ("clipRect", NORMALIZED_RECT),
            ("scale", FLOAT),
            ("scaleOrigin", NORMALIZED_PAIR),
            ("padding", NORMALIZED_RECT),
            ("opacity", FLOAT),
            ("enabled", BOOLEAN),
            ("minSize", RESOLUTION_PAIR),
            ("path", PATH),
            ("effect", STRING),
            ("roundCorners", FLOAT),
            ("color", COLOR),
            ("snapshotSource", STRING),
            ("defaultSnapshot", PATH),
            ("loops", FLOAT),
            ("audio", BOOLEAN),
            ("linearSmooth", BOOLEAN),
            ("saturation", FLOAT),
            ("onclick", STRING),
        ],
    ),
    (
        "carousel",
        &[
            // ES
            ("type", STRING),
            ("size", RESOLUTION_PAIR),
            ("pos", RESOLUTION_PAIR),
            ("origin", NORMALIZED_PAIR),
            ("color", COLOR),
            ("colorEnd", COLOR),
            ("gradientType", STRING),
            ("logoScale", FLOAT),
            ("logoRotation", FLOAT),
            ("logoRotationOrigin", NORMALIZED_PAIR),
            ("logoSize", NORMALIZED_PAIR),
            ("logoAlignment", STRING),
            ("maxLogoCount", FLOAT),
            ("zIndex", FLOAT),
            ("scrollSound", PATH),
            // Batocera
            ("logoPos", NORMALIZED_PAIR),
            ("defaultTransition", STRING),
            ("minLogoOpacity", FLOAT),
            ("transitionSpeed", FLOAT),
            ("scaledLogoSpacing", FLOAT),
            ("systemInfoDelay", FLOAT),
            ("systemInfoCountOnly", BOOLEAN),
        ],
    ),
    (
        "gamecarousel",
        &[
            ("type", STRING),
            ("size", RESOLUTION_PAIR),
            ("pos", RESOLUTION_PAIR),
            ("origin", NORMALIZED_PAIR),
            ("color", COLOR),
            ("colorEnd", COLOR),
            ("gradientType", STRING),
            ("logoScale", FLOAT),
            ("logoRotation", FLOAT),
            ("logoRotationOrigin", NORMALIZED_PAIR),
            ("logoSize", NORMALIZED_PAIR),
            ("logoPos", NORMALIZED_PAIR),
            ("logoAlignment", STRING),
            ("maxLogoCount", FLOAT),
            ("defaultTransition", STRING),
            ("minLogoOpacity", FLOAT),
            ("transitionSpeed", FLOAT),
            ("scaledLogoSpacing", FLOAT),
            ("scrollSound", PATH),
            ("zIndex", FLOAT),
            ("imageSource", STRING),
        ],
    ),
    (
        "menuText",
        &[
            ("fontPath", PATH),
            ("fontSize", RESOLUTION_FLOAT),
            ("separatorColor", COLOR),
            ("selectorColor", COLOR),
            ("selectorColorEnd", COLOR),
            ("selectorGradientType", STRING),
            ("selectedColor", COLOR),
            ("color", COLOR),
        ],
    ),
    (
        "menuTextSmall",
        &[
            ("fontPath", PATH),
            ("fontSize", RESOLUTION_FLOAT),
            ("color", COLOR),
        ],
    ),
    (
        "menuGroup",
        &[
            ("fontPath", PATH),
            ("fontSize", RESOLUTION_FLOAT),
            ("lineSpacing", FLOAT),
            ("alignment", STRING),
            ("backgroundColor", COLOR),
            ("separatorColor", COLOR),
            ("visible", BOOLEAN),
            ("color", COLOR),
        ],
    ),
    (
        "menuBackground",
        &[
            ("path", PATH),
            ("fadePath", PATH),
            ("color", COLOR),
            ("centerColor", COLOR),
            ("cornerSize", NORMALIZED_PAIR),
            ("scrollbarColor", COLOR),
            ("scrollbarSize", FLOAT),
            ("scrollbarCorner", FLOAT),
            ("scrollbarAlignment", STRING),
        ],
    ),
    (
        "menuIcons",
        &[
            ("iconSystem", PATH),
            ("iconUpdates", PATH),
            ("iconControllers", PATH),
            ("iconGames", PATH),
            ("iconUI", PATH),
            ("iconSound", PATH),
            ("iconNetwork", PATH),
            ("iconScraper", PATH),
            ("iconAdvanced", PATH),
            ("iconQuit", PATH),
        ],
    ),
    ("menuGrid", &[("separatorColor", COLOR)]),
    ("menuSwitch", &[("pathOn", PATH), ("pathOff", PATH)]),
    ("menuTextEdit", &[("active", PATH), ("inactive", PATH)]),
    ("menuSlider", &[("path", PATH)]),
    (
        "menuButton",
        &[
            ("cornerSize", NORMALIZED_PAIR),
            ("path", PATH),
            ("filledPath", PATH),
        ],
    ),
];

/// `sElementMap.find(name)` in the `batocera` map.
pub fn find_element_type(name: &str) -> Option<(&'static str, PropertyTypeMap)> {
    ELEMENT_MAP.iter().copied().find(|(t, _)| *t == name)
}

/// A property of a type map.
pub fn find_property(
    type_map: PropertyTypeMap,
    name: &str,
) -> Option<(&'static str, ElementPropertyType)> {
    type_map.iter().copied().find(|(n, _)| *n == name)
}

/// `findPropertyFromBaseClass`: a property of the base types of
/// `type_name`.
pub fn find_property_from_base_class(
    type_name: &str,
    name: &str,
) -> Option<(&'static str, ElementPropertyType)> {
    let mut current = type_name;
    for _ in 0..BASE_CLASSES.len() {
        let (_, base) = BASE_CLASSES.iter().find(|(t, _)| *t == current)?;
        if let Some((_, map)) = find_element_type(base)
            && let Some(found) = find_property(map, name)
        {
            return Some(found);
        }
        current = base;
    }
    None
}

/// The static name of a type or property name known to the `batocera`
/// map (element types, shader types, templates), for names stored in
/// `&'static str` fields.
pub fn static_type_name(name: &str) -> Option<&'static str> {
    find_element_type(name)
        .map(|(t, _)| t)
        .or_else(|| SHADER_TYPES.iter().copied().find(|t| *t == name))
        .or_else(|| TEMPLATES.iter().copied().find(|t| *t == name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retropie_properties_keep_their_types() {
        for (t, props) in super::super::ELEMENT_MAP {
            let (_, b_props) = find_element_type(t).expect("every ES type is in the map");
            for (p, ty) in *props {
                assert_eq!(
                    find_property(b_props, p).map(|(_, ty)| ty),
                    Some(*ty),
                    "{t}.{p}"
                );
            }
        }
    }

    #[test]
    fn no_duplicates() {
        for (i, (t, props)) in ELEMENT_MAP.iter().enumerate() {
            assert!(
                ELEMENT_MAP[i + 1..].iter().all(|(o, _)| o != t),
                "type {t} twice"
            );
            for (j, (p, _)) in props.iter().enumerate() {
                assert!(props[j + 1..].iter().all(|(o, _)| o != p), "{t}.{p} twice");
            }
        }
    }

    #[test]
    fn base_classes() {
        assert_eq!(
            find_property_from_base_class("clock", "fontSize"),
            Some(("fontSize", RESOLUTION_FLOAT))
        );
        assert_eq!(
            find_property_from_base_class("webimage", "maxSize"),
            Some(("maxSize", RESOLUTION_PAIR))
        );
        assert_eq!(find_property_from_base_class("image", "path"), None);
        assert_eq!(static_type_name("menuShader"), Some("menuShader"));
        assert_eq!(static_type_name("nope"), None);
    }
}
