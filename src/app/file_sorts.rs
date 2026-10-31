//! Port of `es-app/src/FileSorts.{h,cpp}` (`FileSorts`): the gamelist sort
//! comparators and the table of sort types shown in the gamelist options.
//!
//! The `compare_*` functions are ES's comparators, line by line. To sort,
//! [`FileData::sort`](crate::app::file_data::FileData::sort) computes each
//! file's comparison key once ([`Comparator::key`]) instead of re-reading
//! the metadata, upper-casing names and re-reading the settings on every
//! comparison like ES: the keys are exactly what the comparators compare,
//! so the order is the same, without allocations in the comparison loop.
//!
//! The sort algorithm itself is a port of libstdc++'s `std::stable_sort`
//! ([`stable_sort`]): `compareTimesPlayed` is not a strict weak ordering
//! when games and folders are mixed (a folder compares equal to every
//! game), and with such a comparator the result depends on the algorithm.

use crate::app::file_data::FileData;
use crate::app::meta_data::{GameMetadata, atoi};
use crate::core::settings;
use crate::core::utils::string_util;

/// `FileData::ComparisonFunction`: one of ES's comparators (a C function
/// pointer in ES).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Comparator {
    Name,
    Rating,
    TimesPlayed,
    LastPlayed,
    NumPlayers,
    ReleaseDate,
    Genre,
    Developer,
    Publisher,
    System,
}

/// `FileData::SortType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SortType {
    pub comparison_function: Comparator,
    pub ascending: bool,
    pub description: &'static str,
}

impl SortType {
    const fn new(
        comparison_function: Comparator,
        ascending: bool,
        description: &'static str,
    ) -> Self {
        Self {
            comparison_function,
            ascending,
            description,
        }
    }
}

/// `FileSorts::SortTypes` (`typesArr`).
pub const SORT_TYPES: [SortType; 20] = [
    SortType::new(Comparator::Name, true, "name, ascending"),
    SortType::new(Comparator::Name, false, "name, descending"),
    SortType::new(Comparator::Rating, true, "rating, ascending"),
    SortType::new(Comparator::Rating, false, "rating, descending"),
    SortType::new(Comparator::TimesPlayed, true, "times played, ascending"),
    SortType::new(Comparator::TimesPlayed, false, "times played, descending"),
    SortType::new(Comparator::LastPlayed, true, "last played, ascending"),
    SortType::new(Comparator::LastPlayed, false, "last played, descending"),
    SortType::new(Comparator::NumPlayers, true, "number players, ascending"),
    SortType::new(Comparator::NumPlayers, false, "number players, descending"),
    SortType::new(Comparator::ReleaseDate, true, "release date, ascending"),
    SortType::new(Comparator::ReleaseDate, false, "release date, descending"),
    SortType::new(Comparator::Genre, true, "genre, ascending"),
    SortType::new(Comparator::Genre, false, "genre, descending"),
    SortType::new(Comparator::Developer, true, "developer, ascending"),
    SortType::new(Comparator::Developer, false, "developer, descending"),
    SortType::new(Comparator::Publisher, true, "publisher, ascending"),
    SortType::new(Comparator::Publisher, false, "publisher, descending"),
    SortType::new(Comparator::System, true, "system, ascending"),
    SortType::new(Comparator::System, false, "system, descending"),
];

//returns if file1 should come before file2
/// `compareName`.
pub fn compare_name(file1: &FileData, file2: &FileData) -> bool {
    // we compare the actual metadata name, as collection files have the system appended which messes up the order
    let mut name1 = string_util::to_upper(file1.metadata.borrow().get("sortname"));
    let mut name2 = string_util::to_upper(file2.metadata.borrow().get("sortname"));
    if name1.is_empty() {
        name1 = string_util::to_upper(file1.metadata.borrow().get("name"));
    }
    if name2.is_empty() {
        name2 = string_util::to_upper(file2.metadata.borrow().get("name"));
    }

    ignore_leading_articles(&mut name1, &mut name2);

    name1 < name2
}

/// `compareRating`.
pub fn compare_rating(file1: &FileData, file2: &FileData) -> bool {
    file1.metadata.borrow().get_float("rating") < file2.metadata.borrow().get_float("rating")
}

/// `compareTimesPlayed`.
pub fn compare_times_played(file1: &FileData, file2: &FileData) -> bool {
    //only games have playcount metadata
    let (md1, md2) = (file1.metadata.borrow(), file2.metadata.borrow());
    if md1.get_type() == GameMetadata && md2.get_type() == GameMetadata {
        return md1.get_int("playcount") < md2.get_int("playcount");
    }

    false
}

/// `compareLastPlayed`.
pub fn compare_last_played(file1: &FileData, file2: &FileData) -> bool {
    // since it's stored as an ISO string (YYYYMMDDTHHMMSS), we can compare as a string
    // as it's a lot faster than the time casts and then time comparisons
    // ES quirk (not kept): folders have no "lastplayed", and ES's
    // `mMap.at("lastplayed")` throws std::out_of_range and aborts when a
    // list with folders is sorted by last played. A folder compares as "".
    let (md1, md2) = (file1.metadata.borrow(), file2.metadata.borrow());
    last_played(&md1) < last_played(&md2)
}

/// `metadata.get("lastplayed")`, `""` for folders (see
/// [`compare_last_played`]).
fn last_played(md: &crate::app::meta_data::MetaDataList) -> &str {
    md.get_opt("lastplayed").unwrap_or("")
}

/// `compareNumPlayers`.
pub fn compare_num_players(file1: &FileData, file2: &FileData) -> bool {
    file1.metadata.borrow().get_int("players") < file2.metadata.borrow().get_int("players")
}

/// `compareReleaseDate`.
pub fn compare_release_date(file1: &FileData, file2: &FileData) -> bool {
    // since it's stored as an ISO string (YYYYMMDDTHHMMSS), we can compare as a string
    // as it's a lot faster than the time casts and then time comparisons
    file1.metadata.borrow().get("releasedate") < file2.metadata.borrow().get("releasedate")
}

/// `compareGenre`.
pub fn compare_genre(file1: &FileData, file2: &FileData) -> bool {
    let genre1 = string_util::to_upper(file1.metadata.borrow().get("genre"));
    let genre2 = string_util::to_upper(file2.metadata.borrow().get("genre"));
    genre1 < genre2
}

/// `compareDeveloper`.
pub fn compare_developer(file1: &FileData, file2: &FileData) -> bool {
    let developer1 = string_util::to_upper(file1.metadata.borrow().get("developer"));
    let developer2 = string_util::to_upper(file2.metadata.borrow().get("developer"));
    developer1 < developer2
}

/// `comparePublisher`.
pub fn compare_publisher(file1: &FileData, file2: &FileData) -> bool {
    let publisher1 = string_util::to_upper(file1.metadata.borrow().get("publisher"));
    let publisher2 = string_util::to_upper(file2.metadata.borrow().get("publisher"));
    publisher1 < publisher2
}

/// `compareSystem`.
pub fn compare_system(file1: &FileData, file2: &FileData) -> bool {
    let system1 = string_util::to_upper(&file1.get_system_name());
    let system2 = string_util::to_upper(&file2.get_system_name());
    system1 < system2
}

/// The leading articles to strip (`" "`-terminated, upper case), when
/// `IgnoreLeadingArticles` is set.
fn leading_articles() -> Option<Vec<String>> {
    if settings::get_bool("IgnoreLeadingArticles") {
        let articles = string_util::delimited_string_to_vector(
            &settings::get_string("LeadingArticles"),
            ",",
            false,
        );
        Some(
            articles
                .iter()
                .map(|a| string_util::to_upper(a) + " ")
                .collect(),
        )
    } else {
        None
    }
}

/// The per-name half of `ignoreLeadingArticles`.
///
/// ES quirk: an article found at the start is then removed everywhere in
/// the name (`replace`), and the articles are tried in turn on the result.
fn strip_leading_articles(name: &mut String, articles: &[String]) {
    for article in articles {
        if string_util::starts_with(&string_util::to_upper(name), article) {
            *name = string_util::replace(&string_util::to_upper(name), article, "");
        }
    }
}

/// `ignoreLeadingArticles`: if the option is enabled, ignore leading
/// articles by temporarily modifying the name prior to sorting (articles
/// are defined within the settings config file).
pub fn ignore_leading_articles(name1: &mut String, name2: &mut String) {
    if let Some(articles) = leading_articles() {
        strip_leading_articles(name1, &articles);
        strip_leading_articles(name2, &articles);
    }
}

/// What a comparator compares, computed once per file for a sort.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SortKey {
    Str(String),
    Float(f32),
    Int(i32),
    /// `playcount` of games, `None` for folders (never ordered).
    TimesPlayed(Option<i32>),
}

/// Settings a sort reads once (ES reads them on every comparison).
pub(crate) struct SortContext {
    articles: Option<Vec<String>>,
}

impl SortContext {
    pub(crate) fn new() -> Self {
        Self {
            articles: leading_articles(),
        }
    }
}

impl Comparator {
    /// `(*comparisonFunction)(file1, file2)`.
    pub fn compare(self, file1: &FileData, file2: &FileData) -> bool {
        match self {
            Comparator::Name => compare_name(file1, file2),
            Comparator::Rating => compare_rating(file1, file2),
            Comparator::TimesPlayed => compare_times_played(file1, file2),
            Comparator::LastPlayed => compare_last_played(file1, file2),
            Comparator::NumPlayers => compare_num_players(file1, file2),
            Comparator::ReleaseDate => compare_release_date(file1, file2),
            Comparator::Genre => compare_genre(file1, file2),
            Comparator::Developer => compare_developer(file1, file2),
            Comparator::Publisher => compare_publisher(file1, file2),
            Comparator::System => compare_system(file1, file2),
        }
    }

    /// The value this comparator compares for `file`.
    pub(crate) fn key(self, file: &FileData, ctx: &SortContext) -> SortKey {
        let md = file.metadata.borrow();
        let upper = |k: &str| SortKey::Str(string_util::to_upper(md.get(k)));
        match self {
            Comparator::Name => {
                let mut name = string_util::to_upper(md.get("sortname"));
                if name.is_empty() {
                    name = string_util::to_upper(md.get("name"));
                }
                if let Some(articles) = &ctx.articles {
                    strip_leading_articles(&mut name, articles);
                }
                SortKey::Str(name)
            }
            Comparator::Rating => SortKey::Float(md.get_float("rating")),
            Comparator::TimesPlayed => SortKey::TimesPlayed(
                (md.get_type() == GameMetadata).then(|| atoi(md.get("playcount"))),
            ),
            Comparator::LastPlayed => SortKey::Str(last_played(&md).to_owned()),
            Comparator::NumPlayers => SortKey::Int(md.get_int("players")),
            Comparator::ReleaseDate => SortKey::Str(md.get("releasedate").to_owned()),
            Comparator::Genre => upper("genre"),
            Comparator::Developer => upper("developer"),
            Comparator::Publisher => upper("publisher"),
            Comparator::System => {
                drop(md);
                SortKey::Str(string_util::to_upper(&file.get_system_name()))
            }
        }
    }
}

/// The comparator applied to two keys of the same comparator.
pub(crate) fn key_less(a: &SortKey, b: &SortKey) -> bool {
    match (a, b) {
        (SortKey::Str(a), SortKey::Str(b)) => a < b,
        (SortKey::Float(a), SortKey::Float(b)) => a < b,
        (SortKey::Int(a), SortKey::Int(b)) => a < b,
        (SortKey::TimesPlayed(Some(a)), SortKey::TimesPlayed(Some(b))) => a < b,
        _ => false,
    }
}

// libstdc++ std::stable_sort ---------------------------------------------

/// `_S_chunk_size`.
const CHUNK_SIZE: usize = 7;

/// `std::stable_sort(first, last, comp)` as libstdc++ implements it (with
/// its temporary buffer of `(len + 1) / 2` elements): same comparisons in
/// the same order, so the same result even for comparators that are not
/// strict weak orderings.
pub fn stable_sort<T: Copy>(v: &mut [T], less: &mut impl FnMut(&T, &T) -> bool) {
    let n = v.len();
    if n == 0 {
        return;
    }
    let len = n.div_ceil(2);
    let mut buffer = vec![v[0]; len];

    // __stable_sort_adaptive
    let (first, second) = v.split_at_mut(len);
    merge_sort_with_buffer(first, &mut buffer, less);
    merge_sort_with_buffer(second, &mut buffer, less);
    merge_adaptive(v, len, &mut buffer, less);
}

/// `__insertion_sort`.
fn insertion_sort<T: Copy>(v: &mut [T], less: &mut impl FnMut(&T, &T) -> bool) {
    for i in 1..v.len() {
        let val = v[i];
        if less(&val, &v[0]) {
            v.copy_within(0..i, 1);
            v[0] = val;
        } else {
            // __unguarded_linear_insert
            let mut j = i;
            while j > 0 && less(&val, &v[j - 1]) {
                v[j] = v[j - 1];
                j -= 1;
            }
            v[j] = val;
        }
    }
}

/// `__chunk_insertion_sort`.
fn chunk_insertion_sort<T: Copy>(
    v: &mut [T],
    chunk_size: usize,
    less: &mut impl FnMut(&T, &T) -> bool,
) {
    let mut first = 0;
    while v.len() - first >= chunk_size {
        insertion_sort(&mut v[first..first + chunk_size], less);
        first += chunk_size;
    }
    insertion_sort(&mut v[first..], less);
}

/// `__move_merge`: merges `a` and `b` into `out`.
fn move_merge<T: Copy>(a: &[T], b: &[T], out: &mut [T], less: &mut impl FnMut(&T, &T) -> bool) {
    let (mut i, mut j, mut k) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        if less(&b[j], &a[i]) {
            out[k] = b[j];
            j += 1;
        } else {
            out[k] = a[i];
            i += 1;
        }
        k += 1;
    }
    let rest_a = a.len() - i;
    out[k..k + rest_a].copy_from_slice(&a[i..]);
    k += rest_a;
    out[k..k + b.len() - j].copy_from_slice(&b[j..]);
}

/// `__merge_sort_loop`.
fn merge_sort_loop<T: Copy>(
    src: &[T],
    dst: &mut [T],
    step_size: usize,
    less: &mut impl FnMut(&T, &T) -> bool,
) {
    let two_step = 2 * step_size;
    let n = src.len();
    let mut first = 0;
    while n - first >= two_step {
        move_merge(
            &src[first..first + step_size],
            &src[first + step_size..first + two_step],
            &mut dst[first..first + two_step],
            less,
        );
        first += two_step;
    }
    let step_size = (n - first).min(step_size);
    move_merge(
        &src[first..first + step_size],
        &src[first + step_size..n],
        &mut dst[first..n],
        less,
    );
}

/// `__merge_sort_with_buffer`.
fn merge_sort_with_buffer<T: Copy>(
    v: &mut [T],
    buffer: &mut [T],
    less: &mut impl FnMut(&T, &T) -> bool,
) {
    let len = v.len();
    let buffer = &mut buffer[..len];
    let mut step_size = CHUNK_SIZE;
    chunk_insertion_sort(v, step_size, less);

    while step_size < len {
        merge_sort_loop(v, buffer, step_size, less);
        step_size *= 2;
        merge_sort_loop(buffer, v, step_size, less);
        step_size *= 2;
    }
}

/// `__merge_adaptive` with a buffer large enough for the smaller half.
fn merge_adaptive<T: Copy>(
    v: &mut [T],
    len1: usize,
    buffer: &mut [T],
    less: &mut impl FnMut(&T, &T) -> bool,
) {
    let n = v.len();
    let len2 = n - len1;
    if len1 <= len2 {
        // __move_merge_adaptive
        buffer[..len1].copy_from_slice(&v[..len1]);
        let (mut i, mut j, mut k) = (0, len1, 0);
        while i < len1 && j < n {
            if less(&v[j], &buffer[i]) {
                v[k] = v[j];
                j += 1;
            } else {
                v[k] = buffer[i];
                i += 1;
            }
            k += 1;
        }
        v[k..k + len1 - i].copy_from_slice(&buffer[i..len1]);
    } else {
        // __move_merge_adaptive_backward
        buffer[..len2].copy_from_slice(&v[len1..]);
        if len1 == 0 {
            v[n - len2..].copy_from_slice(&buffer[..len2]);
            return;
        }
        if len2 == 0 {
            return;
        }
        let (mut last1, mut last2, mut result) = (len1 - 1, len2 - 1, n);
        loop {
            if less(&buffer[last2], &v[last1]) {
                result -= 1;
                v[result] = v[last1];
                if last1 == 0 {
                    v[result - (last2 + 1)..result].copy_from_slice(&buffer[..=last2]);
                    return;
                }
                last1 -= 1;
            } else {
                result -= 1;
                v[result] = buffer[last2];
                if last2 == 0 {
                    return;
                }
                last2 -= 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::{Rng, SeedableRng, rngs::StdRng};

    #[test]
    fn stable_sort_matches_std_for_strict_orderings() {
        let mut rng = StdRng::seed_from_u64(7);
        for n in 0..300 {
            let v: Vec<(u8, usize)> = (0..n).map(|i| (rng.random_range(0..8), i)).collect();
            let mut ours = v.clone();
            stable_sort(&mut ours, &mut |a, b| a.0 < b.0);
            let mut std = v.clone();
            std.sort_by_key(|e| e.0);
            assert_eq!(ours, std, "n = {n}");
        }
    }

    #[test]
    fn stable_sort_with_a_non_strict_comparator() {
        // libstdc++'s result for the times-played comparator with folders
        // (None) mixed in, computed by hand for 3 elements: insertion sort
        // of [5, None, 3] with comp(a, b) = both Some && a < b
        let mut v = [Some(5), None, Some(3)];
        stable_sort(
            &mut v,
            &mut |a: &Option<i32>, b: &Option<i32>| match (a, b) {
                (Some(a), Some(b)) => a < b,
                _ => false,
            },
        );
        // len = 2: [5, None] stays, [3] stays; merge backward: 3 < None is
        // false so 3 stays last; result unchanged
        assert_eq!(v, [Some(5), None, Some(3)]);

        let mut v = [Some(5), Some(3), None];
        stable_sort(
            &mut v,
            &mut |a: &Option<i32>, b: &Option<i32>| match (a, b) {
                (Some(a), Some(b)) => a < b,
                _ => false,
            },
        );
        assert_eq!(v, [Some(3), Some(5), None]);
    }

    #[test]
    fn sort_table() {
        assert_eq!(SORT_TYPES.len(), 20);
        assert_eq!(SORT_TYPES[0].description, "name, ascending");
        assert!(SORT_TYPES[0].ascending);
        assert_eq!(SORT_TYPES[19].comparison_function, Comparator::System);
        assert!(!SORT_TYPES[19].ascending);
    }

    #[test]
    fn articles_quirk() {
        let articles = vec!["THE ".to_owned(), "A ".to_owned()];
        let mut name = "THE A TEAM OF THE A".to_owned();
        strip_leading_articles(&mut name, &articles);
        // every "THE " goes, then the now-leading "A " (everywhere)
        assert_eq!(name, "TEAM OF A");
        let mut name = "THE LEGEND OF THE A TEAM".to_owned();
        strip_leading_articles(&mut name, &articles);
        assert_eq!(name, "LEGEND OF A TEAM");
        let mut name = "ATHENA".to_owned();
        strip_leading_articles(&mut name, &articles);
        assert_eq!(name, "ATHENA");
    }

    #[test]
    fn key_ordering() {
        assert!(key_less(
            &SortKey::Str("A".into()),
            &SortKey::Str("B".into())
        ));
        assert!(!key_less(&SortKey::Float(f32::NAN), &SortKey::Float(1.0)));
        assert!(!key_less(
            &SortKey::TimesPlayed(None),
            &SortKey::TimesPlayed(Some(1))
        ));
        assert!(key_less(
            &SortKey::TimesPlayed(Some(0)),
            &SortKey::TimesPlayed(Some(1))
        ));
        assert!(key_less(&SortKey::Int(-1), &SortKey::Int(1)));
    }
}
