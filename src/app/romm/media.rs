//! The media RomM stores for a game, the metadata each one fills and the
//! cache folder it is kept in (Batocera's `RommMedia`).

use crate::core::locale::n_;

/// A kind of media.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MediaInfo {
    /// The suffix of its settings (`romm.sync.<key>`, `romm.withrom.<key>`).
    pub key: &'static str,
    /// Its name in the menus.
    pub label: &'static str,
    /// The metadata it fills.
    pub field: &'static str,
    /// Its folder in the cache of the server.
    pub folder: &'static str,
    /// The key of the first versions of Batocera's integration.
    pub legacy: &'static str,
    /// The end of the file's name when it is put next to a downloaded
    /// game (`<game>-<suffix>.<ext>`).
    pub suffix: &'static str,
    /// Only offered as the image shown.
    pub image_only: bool,
    /// Offered as the image shown.
    pub can_be_image: bool,
}

const fn media(
    key: &'static str,
    label: &'static str,
    field: &'static str,
    folder: &'static str,
    suffix: &'static str,
) -> MediaInfo {
    MediaInfo {
        key,
        label,
        field,
        folder,
        legacy: "",
        suffix,
        image_only: false,
        can_be_image: true,
    }
}

/// The media, in Batocera's order. A record keeps its media by their
/// position here: append only, or change `snapshot::FORMAT`.
pub const ALL: [MediaInfo; 18] = [
    MediaInfo {
        legacy: "romm.covers",
        ..media("cover", n_("COVER"), "image", "covers", "image")
    },
    MediaInfo {
        legacy: "romm.manuals",
        can_be_image: false,
        ..media("manual", n_("MANUAL"), "manual", "manuals", "manual")
    },
    MediaInfo {
        legacy: "romm.walkthroughs",
        can_be_image: false,
        ..media(
            "walkthrough",
            n_("WALKTHROUGH"),
            "map",
            "walkthroughs",
            "map",
        )
    },
    media("marquee", n_("MARQUEE"), "marquee", "marquees", "marquee"),
    MediaInfo {
        can_be_image: false,
        ..media("bezel", n_("BEZEL"), "bezel", "bezels", "bezel")
    },
    MediaInfo {
        can_be_image: false,
        ..media("video", n_("VIDEO"), "video", "videos", "video")
    },
    media("box", n_("BOX (FRONT)"), "thumbnail", "boxes", "thumb"),
    media(
        "boxback",
        n_("BOX (BACK)"),
        "boxback",
        "boxbacks",
        "boxback",
    ),
    media("box3d", n_("BOX (3D)"), "boxart", "boxes3d", "box"),
    media("fanart", n_("FAN ART"), "fanart", "fanarts", "fanart"),
    media(
        "titleshot",
        n_("TITLE SCREEN"),
        "titleshot",
        "titleshots",
        "titleshot",
    ),
    media("wheel", n_("WHEEL (LOGO)"), "wheel", "wheels", "wheel"),
    media("mix", n_("MIX IMAGE"), "mix", "mixes", "mix"),
    media(
        "cartridge",
        n_("CARTRIDGE / DISC"),
        "cartridge",
        "cartridges",
        "cartridge",
    ),
    media("mixv2", n_("MIX IMAGE (V2)"), "mix", "mixes2", "mixv2"),
    MediaInfo {
        image_only: true,
        ..media(
            "screenshot",
            n_("SCREENSHOT"),
            "image",
            "screenshots",
            "screenshot",
        )
    },
    MediaInfo {
        image_only: true,
        ..media("boxside", n_("BOX (SIDE)"), "image", "boxsides", "boxside")
    },
    MediaInfo {
        image_only: true,
        ..media(
            "coverlarge",
            n_("COVER (LARGE)"),
            "image",
            "coverslarge",
            "coverlarge",
        )
    },
];

/// The number of media kinds.
pub const COUNT: usize = ALL.len();

/// The position of the media called `key`.
pub fn index(key: &str) -> Option<usize> {
    ALL.iter().position(|m| m.key == key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_folders_are_unique() {
        for (i, a) in ALL.iter().enumerate() {
            assert_eq!(index(a.key), Some(i));
            for b in &ALL[i + 1..] {
                assert_ne!(a.key, b.key);
                assert_ne!(a.folder, b.folder);
            }
            assert!(a.can_be_image || !a.image_only);
        }
        assert_eq!(index("nothing"), None);
    }

    #[test]
    fn every_field_is_a_metadata_key() {
        use crate::app::meta_data::{GameMetadata, get_mdd_by_type, get_sparse_mdd_by_type};
        for m in &ALL {
            assert!(
                get_mdd_by_type(GameMetadata)
                    .iter()
                    .any(|d| d.key == m.field)
                    || get_sparse_mdd_by_type(GameMetadata)
                        .iter()
                        .any(|d| d.key == m.field),
                "{}",
                m.field
            );
        }
    }
}
