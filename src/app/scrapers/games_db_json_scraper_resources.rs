//! Port of `es-app/src/scrapers/GamesDBJSONScraperResources.{h,cpp}`: the
//! TheGamesDB API key and the developer / publisher / genre names, cached
//! in `~/.emulationstation/scrapers/gamesdb_*.json`.

use std::collections::HashMap;
use std::time::Duration;

use crate::core::http_req::{HttpReq, Status as HttpStatus};
use crate::core::utils::file_system_util;

use super::rapid_json::{Document, get_parse_error_en};

const GAMES_DB_API_KEY: &str = "445fcbc3f32bb2474bc27016b99eb963d318ee3a608212c543b9a79de1041600";

const MAX_WAIT_MS: u64 = 90000;

/// `MAX_WAIT_MS`: the longest a TheGamesDB answer waits for the resource
/// downloads before being processed without them.
pub const MAX_WAIT: Duration = Duration::from_millis(MAX_WAIT_MS);

const SCRAPER_RESOURCES_DIR: &str = "scrapers";
const DEVELOPERS_JSON_FILE: &str = "gamesdb_developers.json";
const PUBLISHERS_JSON_FILE: &str = "gamesdb_publishers.json";
const GENRES_JSON_FILE: &str = "gamesdb_genres.json";
const DEVELOPERS_ENDPOINT: &str = "/Developers";
const PUBLISHERS_ENDPOINT: &str = "/Publishers";
const GENRES_ENDPOINT: &str = "/Genres";

/// `"https://api.thegamesdb.net/v1"`, the base of every TheGamesDB URL
/// (ES writes the literal in both scraper files). Tests point it to a
/// local server.
pub(crate) fn gamesdb_api_url() -> String {
    #[cfg(test)]
    if let Some(url) = test_api_url::get() {
        return url;
    }
    "https://api.thegamesdb.net/v1".to_owned()
}

#[cfg(test)]
pub(crate) mod test_api_url {
    use std::cell::RefCell;

    thread_local! {
        static URL: RefCell<Option<String>> = const { RefCell::new(None) };
    }

    pub fn set(url: Option<String>) {
        URL.with(|u| *u.borrow_mut() = url);
    }

    pub fn get() -> Option<String> {
        URL.with(|u| u.borrow().clone())
    }
}

fn gen_file_path(file_name: &str) -> String {
    file_system_util::get_generic_path(&(get_scrapers_resouce_dir() + "/" + file_name))
}

fn ensure_scrapers_resources_dir() {
    let path = get_scrapers_resouce_dir();
    if !file_system_util::exists(&path) {
        file_system_util::create_directory(&path);
    }
}

/// `getScrapersResouceDir` (sic).
pub fn get_scrapers_resouce_dir() -> String {
    file_system_util::get_generic_path(
        &(crate::core::paths::user_es() + "/" + SCRAPER_RESOURCES_DIR),
    )
}

/// `struct TheGamesDBJSONRequestResources`.
#[derive(Default)]
pub struct TheGamesDBJSONRequestResources {
    pub gamesdb_new_developers_map: HashMap<i32, String>,
    pub gamesdb_new_publishers_map: HashMap<i32, String>,
    pub gamesdb_new_genres_map: HashMap<i32, String>,

    gamesdb_developers_resource_request: Option<HttpReq>,
    gamesdb_publishers_resource_request: Option<HttpReq>,
    gamesdb_genres_resource_request: Option<HttpReq>,
}

impl TheGamesDBJSONRequestResources {
    pub fn new() -> Self {
        Self::default()
    }

    /// `getApiKey`.
    pub fn get_api_key(&self) -> String {
        GAMES_DB_API_KEY.to_owned()
    }

    /// `prepare`: loads the cached resources, and starts downloading those
    /// that are missing.
    pub fn prepare(&mut self) {
        if self.check_loaded() {
            return;
        }

        if load_resource(
            &mut self.gamesdb_new_developers_map,
            "developers",
            &gen_file_path(DEVELOPERS_JSON_FILE),
        ) != 0
            && self.gamesdb_developers_resource_request.is_none()
        {
            self.gamesdb_developers_resource_request =
                Some(self.fetch_resource(DEVELOPERS_ENDPOINT));
        }
        if load_resource(
            &mut self.gamesdb_new_publishers_map,
            "publishers",
            &gen_file_path(PUBLISHERS_JSON_FILE),
        ) != 0
            && self.gamesdb_publishers_resource_request.is_none()
        {
            self.gamesdb_publishers_resource_request =
                Some(self.fetch_resource(PUBLISHERS_ENDPOINT));
        }
        if load_resource(
            &mut self.gamesdb_new_genres_map,
            "genres",
            &gen_file_path(GENRES_JSON_FILE),
        ) != 0
            && self.gamesdb_genres_resource_request.is_none()
        {
            self.gamesdb_genres_resource_request = Some(self.fetch_resource(GENRES_ENDPOINT));
        }
    }

    /// `ensureResources`, one step: saves and loads the resource downloads
    /// started by [`prepare`](Self::prepare) that finished; true once none
    /// is left (or everything is loaded).
    ///
    /// ES bug fixed: ES sleeps in a loop here, on the UI thread during a
    /// manual search, until the downloads end (up to 90 s, the screen
    /// frozen). The caller polls this instead, and gives up after
    /// [`MAX_WAIT`] ("Timed out while waiting for resources").
    pub fn ensure_resources(&mut self) -> bool {
        if self.check_loaded() {
            return true;
        }

        if let Some(req) = &mut self.gamesdb_developers_resource_request
            && save_resource(
                Some(req),
                &mut self.gamesdb_new_developers_map,
                "developers",
                &gen_file_path(DEVELOPERS_JSON_FILE),
            )
        {
            self.gamesdb_developers_resource_request = None;
        }
        if let Some(req) = &mut self.gamesdb_publishers_resource_request
            && save_resource(
                Some(req),
                &mut self.gamesdb_new_publishers_map,
                "publishers",
                &gen_file_path(PUBLISHERS_JSON_FILE),
            )
        {
            self.gamesdb_publishers_resource_request = None;
        }
        if let Some(req) = &mut self.gamesdb_genres_resource_request
            && save_resource(
                Some(req),
                &mut self.gamesdb_new_genres_map,
                "genres",
                &gen_file_path(GENRES_JSON_FILE),
            )
        {
            self.gamesdb_genres_resource_request = None;
        }

        self.gamesdb_developers_resource_request.is_none()
            && self.gamesdb_publishers_resource_request.is_none()
            && self.gamesdb_genres_resource_request.is_none()
    }

    /// `checkLoaded`.
    fn check_loaded(&self) -> bool {
        !self.gamesdb_new_genres_map.is_empty()
            && !self.gamesdb_new_developers_map.is_empty()
            && !self.gamesdb_new_publishers_map.is_empty()
    }

    /// `fetchResource`.
    fn fetch_resource(&self, endpoint: &str) -> HttpReq {
        let mut path = gamesdb_api_url();
        path += endpoint;
        path += &("?apikey=".to_owned() + &self.get_api_key());

        HttpReq::new(&path)
    }
}

/// `saveResource`: true once the request is finished (and its content
/// saved and loaded when it succeeded).
fn save_resource(
    req: Option<&mut HttpReq>,
    resource: &mut HashMap<i32, String>,
    resource_name: &str,
    file_name: &str,
) -> bool {
    let Some(req) = req else {
        log::error!("Http request pointer was null\n");
        return true;
    };
    if req.status() == HttpStatus::InProgress {
        return false; // Not ready: wait some more
    }
    if req.status() != HttpStatus::Success {
        log::error!(
            "Resource request for {file_name} failed:\n\t{}",
            req.get_error_msg()
        );
        return true; // Request failed, resetting request.
    }

    ensure_scrapers_resources_dir();

    // std::ofstream: failures are ignored
    // ES bug fixed: written in place, an interrupted write left a truncated
    // resource that failed to load at every start; replaced atomically
    let _ = file_system_util::write_file_atomic(file_name, req.get_content());
    load_resource(resource, resource_name, file_name);
    true
}

/// `loadResource`: merges the `data.<resource_name>` entries of the JSON
/// file into `resource`. Returns 0 on success, 1 when the file cannot be
/// read or parsed, or when `resource` is still empty.
fn load_resource(resource: &mut HashMap<i32, String>, resource_name: &str, file_name: &str) -> i32 {
    let Ok(buffer) = std::fs::read(file_name) else {
        return 1;
    };
    let doc = Document::parse(&buffer);

    if let Some(code) = doc.get_parse_error() {
        let err = format!(
            "TheGamesDBJSONRequest - Error parsing JSON for resource file {file_name}:\n\t{}",
            get_parse_error_en(code)
        );
        log::error!("{err}");
        return 1;
    }

    let root = doc.root();
    if !root.has_member("data")
        || !root.get("data").has_member(resource_name)
        || !root.get("data").get(resource_name).is_object()
    {
        let err = "TheGamesDBJSONRequest - Response had no resource data.\n";
        log::error!("{err}");
        return 1;
    }
    let data = root.get("data").get(resource_name);

    for (_, entry) in data.members() {
        if !entry.is_object()
            || !entry.has_member("id")
            || !entry.get("id").is_int()
            || !entry.has_member("name")
            || !entry.get("name").is_string()
        {
            continue;
        }
        resource.insert(
            entry.get("id").get_int(),
            entry.get("name").get_string().into_owned(),
        );
    }
    i32::from(resource.is_empty())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::app::scrapers::scraper::test_util::{TestServer, home};

    pub fn developers() -> Vec<u8> {
        br#"{"code":200,"status":"Success","data":{"count":3,"developers":{
            "1":{"id":1,"name":"Nintendo EAD"},
            "7":{"id":7,"name":"Konami"},
            "8":{"id":"8","name":"Bad id"},
            "9":{"id":9,"name":null}}},"remaining_monthly_allowance":2999}"#
            .to_vec()
    }

    pub fn publishers() -> Vec<u8> {
        br#"{"code":200,"status":"Success","data":{"count":2,"publishers":{
            "3":{"id":3,"name":"Nintendo"},"4":{"id":4,"name":"Capcom"}}}}"#
            .to_vec()
    }

    pub fn genres() -> Vec<u8> {
        br#"{"code":200,"status":"Success","data":{"count":3,"genres":{
            "1":{"id":1,"name":"Action"},"2":{"id":2,"name":"Adventure"},
            "15":{"id":15,"name":"Platform"}}}}"#
            .to_vec()
    }

    pub fn resource_routes() -> Vec<(String, Vec<u8>)> {
        vec![
            ("/v1/Developers?apikey=".to_owned(), developers()),
            ("/v1/Publishers?apikey=".to_owned(), publishers()),
            ("/v1/Genres?apikey=".to_owned(), genres()),
        ]
    }

    /// Polls `ensure_resources` until it is done.
    fn ensure(res: &mut TheGamesDBJSONRequestResources) {
        let start = std::time::Instant::now();
        while !res.ensure_resources() {
            assert!(start.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn download_cache_and_reload() {
        let home = home();
        let server = TestServer::start(resource_routes());
        test_api_url::set(Some(format!("{}/v1", server.base)));

        assert_eq!(
            get_scrapers_resouce_dir(),
            format!("{}/.emulationstation/scrapers", home.home)
        );

        let mut res = TheGamesDBJSONRequestResources::new();
        res.prepare();
        ensure(&mut res);
        assert_eq!(res.gamesdb_new_developers_map.len(), 2);
        assert_eq!(res.gamesdb_new_developers_map[&7], "Konami");
        assert_eq!(res.gamesdb_new_publishers_map[&4], "Capcom");
        assert_eq!(res.gamesdb_new_genres_map[&15], "Platform");
        let mut requests = server.requests();
        requests.sort();
        let key = "445fcbc3f32bb2474bc27016b99eb963d318ee3a608212c543b9a79de1041600";
        assert_eq!(
            requests,
            vec![
                format!("/v1/Developers?apikey={key}"),
                format!("/v1/Genres?apikey={key}"),
                format!("/v1/Publishers?apikey={key}"),
            ]
        );
        for file in [DEVELOPERS_JSON_FILE, PUBLISHERS_JSON_FILE, GENRES_JSON_FILE] {
            assert!(file_system_util::exists(&format!(
                "{}/.emulationstation/scrapers/{file}",
                home.home
            )));
        }

        // loaded: nothing to do
        res.prepare();
        assert_eq!(server.requests().len(), 3);

        // a new instance reads the cache
        let mut res = TheGamesDBJSONRequestResources::new();
        res.prepare();
        ensure(&mut res);
        assert_eq!(server.requests().len(), 3);
        assert_eq!(res.gamesdb_new_developers_map[&1], "Nintendo EAD");

        // a broken cache file is downloaded again
        std::fs::write(gen_file_path(GENRES_JSON_FILE), "{\"data\":").unwrap();
        let mut res = TheGamesDBJSONRequestResources::new();
        res.prepare();
        assert!(res.gamesdb_genres_resource_request.is_some());
        assert!(res.gamesdb_developers_resource_request.is_none());
        ensure(&mut res);
        assert_eq!(res.gamesdb_new_genres_map.len(), 3);
        test_api_url::set(None);
    }

    #[test]
    fn load_resource_errors() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("r.json");
        let file = file.to_str().unwrap();
        let mut map = HashMap::new();
        assert_eq!(load_resource(&mut map, "genres", file), 1);
        std::fs::write(file, "{]").unwrap();
        assert_eq!(load_resource(&mut map, "genres", file), 1);
        std::fs::write(file, r#"{"data":{"genres":[]}}"#).unwrap();
        assert_eq!(load_resource(&mut map, "genres", file), 1);
        std::fs::write(file, r#"{"data":{"genres":{"1":{"id":1.0,"name":"x"}}}}"#).unwrap();
        assert_eq!(load_resource(&mut map, "genres", file), 1);
        // duplicates: the last one wins; entries merge into the map
        std::fs::write(
            file,
            r#"{"data":{"genres":{"a":{"id":1,"name":"x"},"a":{"id":1,"name":"y"}}}}"#,
        )
        .unwrap();
        assert_eq!(load_resource(&mut map, "genres", file), 0);
        assert_eq!(map[&1], "y");
        std::fs::write(file, r#"{"data":{"genres":{"b":{"id":2,"name":"z"}}}}"#).unwrap();
        assert_eq!(load_resource(&mut map, "genres", file), 0);
        assert_eq!(map.len(), 2);
    }
}
