//! Batocera's `ApiSystem` for the BIOS check, the shader sets and video
//! filters, the software update, the content downloader
//! (`batocera-store`) and the bezel project
//! (`batocera-es-thebezelproject`).

use super::{
    execute_enumeration_script, execute_logged_script, execute_script, execute_script_with, runner,
    shell_quote,
};
use crate::core::paths;
use crate::core::utils::pugixml::XmlDocument;

// ---- BIOS --------------------------------------------------------------------

/// A BIOS file of `batocera-systems` (`BiosFile`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BiosFile {
    /// `MISSING` or `INVALID`.
    pub status: String,
    pub md5: String,
    pub path: String,
}

/// A system and its BIOS files (`BiosSystem`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BiosSystem {
    pub name: String,
    pub bios: Vec<BiosFile>,
}

/// `getBiosInformations(system)`: `batocera-systems [--filter <system>]`,
/// the systems with a missing or invalid BIOS file.
pub fn get_bios_informations(system: &str) -> Vec<BiosSystem> {
    let mut cmd = "batocera-systems".to_owned();
    if !system.is_empty() {
        cmd += " --filter ";
        cmd += &shell_quote(system);
    }
    parse_bios_informations(&execute_enumeration_script(&cmd))
}

/// The `> <system>` lines, each followed by its `<status> <md5> <path>`
/// lines (the path may hold spaces); other lines (`No missing bios`)
/// before a system are ignored.
pub fn parse_bios_informations(lines: &[String]) -> Vec<BiosSystem> {
    let mut res = Vec::new();
    let mut current: Option<BiosSystem> = None;
    for line in lines {
        if let Some(name) = line.strip_prefix("> ") {
            if let Some(system) = current.take() {
                res.push(system);
            }
            current = Some(BiosSystem {
                name: name.to_owned(),
                bios: Vec::new(),
            });
            continue;
        }
        // Batocera's split keeps the empty words: status, md5, then the
        // rest of the line
        let mut tokens = line.splitn(3, ' ');
        if let (Some(status), Some(md5), Some(path), Some(system)) = (
            tokens.next(),
            tokens.next(),
            tokens.next(),
            current.as_mut(),
        ) {
            system.bios.push(BiosFile {
                status: status.to_owned(),
                md5: md5.to_owned(),
                path: path.to_owned(),
            });
        }
    }
    if let Some(system) = current {
        res.push(system);
    }
    res
}

/// Whether `system` misses a BIOS file (`checkLaunchOptions`): its entry
/// of `batocera-systems --filter <system>` has a `MISSING` file.
pub fn has_missing_bios(system: &str) -> bool {
    get_bios_informations(system)
        .iter()
        .find(|x| x.name == system)
        .is_some_and(|x| x.bios.iter().any(|f| f.status == "MISSING"))
}

// ---- shaders and video filters -----------------------------------------------

/// `getShaderList(system, emulator, core)`: the folders of the user's then
/// Batocera's shader configurations holding a `rendering-defaults.yml`
/// (the `configs` folder itself excluded), sorted. Batocera ignores the
/// system, emulator and core.
pub fn get_shader_list() -> Vec<String> {
    let p = paths::get();
    get_shader_list_in(&[&p.user_shaders, &p.shaders])
}

/// [`get_shader_list`] in `folders`.
pub fn get_shader_list_in(folders: &[&str]) -> Vec<String> {
    let mut ret: Vec<String> = Vec::new();
    for folder in folders {
        let mut files = Vec::new();
        dir_content_recursive(std::path::Path::new(folder), &mut files);
        for file in files {
            if file
                .file_name()
                .is_some_and(|n| n == "rendering-defaults.yml")
            {
                let Some(parent) = file
                    .parent()
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().into_owned())
                else {
                    continue;
                };
                if parent == "configs" {
                    continue;
                }
                if !ret.contains(&parent) {
                    ret.push(parent);
                }
            }
        }
    }
    ret.sort();
    ret
}

/// `getDirContent(path, true)`: every file and folder below `path`.
fn dir_content_recursive(path: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(dir) = std::fs::read_dir(path) else {
        return;
    };
    let mut entries: Vec<_> = dir.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let p = entry.path();
        let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
        out.push(p.clone());
        if is_dir {
            dir_content_recursive(&p, out);
        }
    }
}

/// `getVideoFilterList(system, emulator, core)`: the `.filt` files of the
/// user's then Batocera's video filter folders, without the extension,
/// sorted (none on Batocera unless `emulationstation.ini` names the
/// folders).
pub fn get_video_filter_list() -> Vec<String> {
    let p = paths::get();
    get_video_filter_list_in(&[&p.user_video_filters, &p.video_filters])
}

/// [`get_video_filter_list`] in `folders`.
pub fn get_video_filter_list_in(folders: &[&str]) -> Vec<String> {
    let mut ret: Vec<String> = Vec::new();
    for folder in folders {
        if folder.is_empty() {
            continue;
        }
        let Ok(dir) = std::fs::read_dir(folder) else {
            continue;
        };
        for entry in dir.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some((stem, ext)) = name.rsplit_once('.') else {
                continue;
            };
            // Batocera bug fixed: the duplicate test compared the file name
            // with the names without extension, so a filter in both
            // folders was listed twice
            if ext == "filt" && !ret.iter().any(|f| f == stem) {
                ret.push(stem.to_owned());
            }
        }
    }
    ret.sort();
    ret
}

// ---- software update ---------------------------------------------------------

/// `canUpdate(output)`: `batocera-config canupdate` exits with 0; its
/// output lines (the new version).
pub fn can_update() -> (bool, Vec<String>) {
    log::debug!("ApiSystem::canUpdate");
    let (output, code) = runner::popen("batocera-config canupdate");
    if code == 0 {
        log::info!("Can update ");
        return (true, output);
    }
    log::info!("Cannot update ");
    (false, output)
}

/// `updateSystem(func)`: `batocera-upgrade`, its lines to `func` and to
/// `batocera-upgrade.log`; the last line and the exit code.
pub fn update_system(func: &dyn Fn(&str)) -> (String, i32) {
    log::debug!("ApiSystem::updateSystem");
    execute_logged_script("batocera-upgrade", "batocera-upgrade.log", true, func)
}

/// `canLocalUpdate()`: `batocera-upgrade --check-media-upgrade` exits with
/// 0 (the script found a `boot.tar.xz` at the root of a drive mounted
/// under `/media`, or in its `batocera/` folder).
#[must_use]
pub fn can_local_update() -> bool {
    log::debug!("ApiSystem::canMediaUpgrade");
    let (_, code) = runner::popen("batocera-upgrade --check-media-upgrade");
    if code == 0 {
        log::info!("Can media upgrade");
        return true;
    }
    log::info!("Cannot media upgrade");
    false
}

/// `updateSystem(func, fromlocalmedia = true)`: `batocera-upgrade
/// --media-upgrade --media`, which installs that `boot.tar.xz`; as
/// [`update_system`].
#[must_use]
pub fn update_system_from_media(func: &dyn Fn(&str)) -> (String, i32) {
    log::debug!("ApiSystem::updateSystem");
    execute_logged_script(
        "batocera-upgrade --media-upgrade --media",
        "batocera-upgrade.log",
        true,
        func,
    )
}

/// `getApplicationName()`: Batocera's `about.info` up to its version, else
/// `BATOCERA`.
pub fn get_application_name() -> String {
    // Paths::findEmulationStationFile: the program folder, the user's
    // folder, then its parent
    let p = paths::get();
    let user = p.user_emulation_station.trim_end_matches('/');
    let found = [
        format!("{}/about.info", p.emulation_station.trim_end_matches('/')),
        format!("{user}/about.info"),
        format!(
            "{}/about.info",
            crate::core::utils::file_system_util::get_parent(user)
        ),
    ]
    .into_iter()
    .find_map(|f| std::fs::read_to_string(f).ok());
    let Some(about) = found else {
        return "BATOCERA".to_owned();
    };
    let about = about.replace(['\r', '\n'], "");
    let ver = super::get_version(false);
    let cut = about
        .find(&format!(" V{ver}"))
        .or_else(|| about.find(&format!(" {ver}")))
        .or_else(|| about.find(&ver));
    match cut {
        Some(cut) => about[..cut].to_owned(),
        None => about,
    }
}

// ---- content downloader ------------------------------------------------------

/// A package of `batocera-store list` (`PacmanPackage`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PacmanPackage {
    pub name: String,
    pub repository: String,
    pub available_version: String,
    pub description: String,
    pub group: String,
    pub licenses: Vec<String>,
    pub packager: String,
    pub status: String,
    pub url: String,
    pub arch: String,
    pub download_size: i64,
    pub installed_size: i64,
    pub preview_url: String,
}

impl PacmanPackage {
    /// `isInstalled()`.
    pub fn is_installed(&self) -> bool {
        self.status == "installed"
    }
}

/// `getBatoceraStorePackages()`: the `<packages>` document `batocera-store
/// list` prints.
pub fn get_batocera_store_packages() -> Vec<PacmanPackage> {
    log::debug!("ApiSystem::getBatoceraStorePackages");
    let res = execute_enumeration_script("batocera-store list");
    parse_store_packages(&res.join("\n"))
}

/// The packages of a `batocera-store list` document.
pub fn parse_store_packages(data: &str) -> Vec<PacmanPackage> {
    let mut packages = Vec::new();
    if data.is_empty() {
        log::error!("Package list is empty");
        return packages;
    }
    let mut doc = XmlDocument::new();
    if !doc.load_string(data).ok() {
        log::error!("Unable to parse packages");
        return packages;
    }
    let Some(root) = doc.child("packages") else {
        log::error!("Could not find <packages> node");
        return packages;
    };
    let mut pkg_node = root.child("package");
    while let Some(pkg) = pkg_node {
        let mut package = PacmanPackage::default();
        let mut node = pkg.first_child();
        while let Some(n) = node {
            let text = n.text().get();
            let number = || text.trim().parse::<i64>().unwrap_or(0);
            match n.name() {
                "name" => package.name = text.to_owned(),
                "repository" => package.repository = text.to_owned(),
                "available_version" => package.available_version = text.to_owned(),
                "description" => package.description = text.to_owned(),
                "group" => package.group = text.to_owned(),
                "license" => package.licenses.push(text.to_owned()),
                "packager" => package.packager = text.to_owned(),
                "status" => package.status = text.to_owned(),
                "url" => package.url = text.to_owned(),
                "arch" => package.arch = text.to_owned(),
                "download_size" => package.download_size = number(),
                "installed_size" => package.installed_size = number(),
                "preview_url" => package.preview_url = text.to_owned(),
                _ => {}
            }
            node = n.next_sibling();
        }
        if !package.name.is_empty() {
            packages.push(package);
        }
        pkg_node = pkg.next_sibling_named("package");
    }
    packages
}

/// `installBatoceraStorePackage(name, func)`.
pub fn install_batocera_store_package(name: &str, func: &dyn Fn(&str)) -> (String, i32) {
    execute_script_with(
        &format!("batocera-store install {}", shell_quote(name)),
        Some(func),
    )
}

/// `uninstallBatoceraStorePackage(name, func)`.
pub fn uninstall_batocera_store_package(name: &str, func: &dyn Fn(&str)) -> (String, i32) {
    execute_script_with(
        &format!("batocera-store remove {}", shell_quote(name)),
        Some(func),
    )
}

/// `refreshBatoceraStorePackageList()`.
pub fn refresh_batocera_store_package_list() {
    execute_script("batocera-store refresh");
    execute_script("batocera-store clean-all");
}

/// `updateBatoceraStorePackageList()`.
pub fn update_batocera_store_package_list() {
    execute_script("batocera-store update");
}

/// `getRunningArchitecture()`: `uname -m`.
pub fn get_running_architecture() -> String {
    execute_enumeration_script("uname -m")
        .into_iter()
        .next()
        .unwrap_or_default()
}

// ---- the bezel project -------------------------------------------------------

/// A system of `batocera-es-thebezelproject list` (`BatoceraBezel`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BatoceraBezel {
    pub name: String,
    pub url: String,
    pub folder_path: String,
    pub is_installed: bool,
}

/// `getBatoceraBezelsList()`.
pub fn get_batocera_bezels_list() -> Vec<BatoceraBezel> {
    log::info!("ApiSystem::getBatoceraBezelsList");
    parse_bezels_list(&execute_enumeration_script(
        "batocera-es-thebezelproject list",
    ))
}

/// The `[I]` (installed) and `[A]` (available) lines: `<state> <system>
/// <url> <folder>`, the URL `-` meaning the folder.
pub fn parse_bezels_list(lines: &[String]) -> Vec<BatoceraBezel> {
    let mut res = Vec::new();
    for line in lines {
        // Batocera's splitAny keeps the empty words
        let parts: Vec<&str> = line.split([' ', '\t']).collect();
        if parts.len() < 2 {
            continue;
        }
        if !parts[0].starts_with("[I]") && !parts[0].starts_with("[A]") {
            continue;
        }
        // Batocera bug fixed: a `-` URL without a folder read past the
        // words
        let url = match parts.get(2) {
            None => "",
            Some(&"-") => parts.get(3).copied().unwrap_or(""),
            Some(url) => url,
        };
        let bz = BatoceraBezel {
            is_installed: parts[0].starts_with("[I]"),
            name: parts[1].to_owned(),
            url: url.to_owned(),
            folder_path: parts.get(3).copied().unwrap_or("").to_owned(),
        };
        if bz.name != "?" {
            res.push(bz);
        }
    }
    res
}

/// `installBatoceraBezel(system, func)`.
pub fn install_batocera_bezel(system: &str, func: &dyn Fn(&str)) -> (String, i32) {
    execute_script_with(
        &format!(
            "batocera-es-thebezelproject install {}",
            shell_quote(system)
        ),
        Some(func),
    )
}

/// `uninstallBatoceraBezel(system, func)`.
pub fn uninstall_batocera_bezel(system: &str, func: &dyn Fn(&str)) -> (String, i32) {
    execute_script_with(
        &format!("batocera-es-thebezelproject remove {}", shell_quote(system)),
        Some(func),
    )
}

// ---- decorations -------------------------------------------------------------

/// A decoration set (`DecorationSetInfo`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DecorationSetInfo {
    pub name: String,
    pub path: String,
    /// Its preview: `systems/<system>.png` of a `default*` set, else its
    /// `default.png`; empty without one.
    pub image_url: String,
}

/// `GuiMenu::getDecorationsSets(system)`: the folders of the user's then
/// Batocera's decoration folders, sorted by name, each name once; none
/// without a system.
pub fn get_decorations_sets(system: Option<&str>) -> Vec<DecorationSetInfo> {
    let p = paths::get();
    get_decorations_sets_in(&[&p.user_decorations, &p.decorations], system)
}

/// [`get_decorations_sets`] in `folders`.
pub fn get_decorations_sets_in(folders: &[&str], system: Option<&str>) -> Vec<DecorationSetInfo> {
    let mut sets: Vec<DecorationSetInfo> = Vec::new();
    let Some(system) = system else {
        return sets;
    };
    for path in folders {
        let Ok(dir) = std::fs::read_dir(path) else {
            continue;
        };
        for entry in dir.flatten() {
            if !entry.path().is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let folder = format!("{path}/{name}");
            let mut info = DecorationSetInfo {
                name,
                path: folder.clone(),
                image_url: String::new(),
            };
            if info.name.starts_with("default") {
                let system_img = format!("{path}/{}/systems/{system}.png", info.name);
                if std::path::Path::new(&system_img).exists() {
                    info.image_url = system_img;
                }
            }
            if info.image_url.is_empty() {
                let img = format!("{folder}/default.png");
                if std::path::Path::new(&img).exists() {
                    info.image_url = img;
                }
            }
            sets.push(info);
        }
    }
    // sort and remove duplicates
    sets.sort_by(|a, b| a.name.cmp(&b.name));
    sets.dedup_by(|b, a| a.name == b.name);
    sets
}
