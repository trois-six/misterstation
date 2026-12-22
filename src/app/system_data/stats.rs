//! Batocera's per-system statistics (D31): `GameCountInfo`, computed in
//! one pass over the displayed games the first time something asks (a
//! theme binding, the system view's game count) and kept until
//! `updateDisplayedGameCount` invalidates it.

use crate::app::file_data::{FileDataRef, FileType};
use crate::core::utils::time_util;

/// Batocera's `GameCountInfo`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameCountInfo {
    /// Games passing the filters.
    pub visible_games: usize,
    /// Games, without the filters.
    pub total_games: usize,
    /// Sum of the play counts.
    pub play_count: i64,
    pub favorite_count: usize,
    pub hidden_count: usize,
    /// Games played at least once.
    pub games_played: usize,
    /// Sum of the play times, in seconds.
    pub play_time: i64,
    /// The game played the longest, else the one launched most often.
    pub most_played: String,
    /// The latest `lastplayed` (`%Y%m%dT%H%M%S`), `""` when none.
    pub last_played_date: String,
}

impl GameCountInfo {
    /// `getGameCountInfo`'s pass over the displayed games (`games`) of a
    /// system with `total` games without filters.
    pub fn compute(games: &[FileDataRef], total: usize) -> Self {
        let mut info = GameCountInfo {
            visible_games: games.len(),
            total_games: total,
            ..Self::default()
        };

        let mut most_play_count = 0;
        let mut game_time = 0;
        let mut most_count_played = String::new();

        for game in games.iter().filter(|g| g.get_type() == FileType::Game) {
            let md = game.metadata.borrow();
            if md.get("favorite") == "true" {
                info.favorite_count += 1;
            }

            if md.get("hidden") == "true" {
                info.hidden_count += 1;
            }

            // Batocera's `toInteger` (`"2x"` is 0, C's `atoi` gave 2)
            let play_count = i64::from(crate::core::utils::string_util::to_integer(
                md.get("playcount"),
            ));
            if play_count > 0 {
                info.games_played += 1;
                info.play_count += play_count;

                if play_count > most_play_count {
                    most_count_played = md.get("name").to_owned();
                    most_play_count = play_count;
                }
            }

            let seconds = i64::from(crate::core::utils::c_num::atoi(md.get("gametime")));
            if seconds > 0 {
                info.play_time += seconds;

                if seconds > game_time {
                    info.most_played = md.get("name").to_owned();
                    game_time = seconds;
                }
            }

            let last_played = md.get("lastplayed");
            // ES's default "0" (and "not-a-date-time") is no date
            if last_played.len() > 1
                && last_played.as_bytes()[0].is_ascii_digit()
                && last_played > info.last_played_date.as_str()
            {
                info.last_played_date = last_played.to_owned();
            }
        }

        if info.most_played.is_empty() && !most_count_played.is_empty() {
            info.most_played = most_count_played;
        }

        info
    }

    /// The `total` binding: `visible / total` when filtered.
    pub fn total_text(&self) -> String {
        if self.total_games != self.visible_games {
            return format!("{} / {}", self.visible_games, self.total_games);
        }

        self.total_games.to_string()
    }

    /// The `gameTime` binding: `[DD:]HH:MM:SS` or `MM:SS`; `None` when no
    /// time was played.
    pub fn game_time_text(&self) -> Option<String> {
        if self.play_time == 0 {
            return None;
        }

        Some(time_util::seconds_to_clock(self.play_time, ':'))
    }

    /// The `lastPlayedDate` binding: the date in the locale's format
    /// (`%x` after Batocera's `setlocale(LC_TIME, "")`), `""` when none.
    pub fn last_played_text(&self) -> String {
        if self.last_played_date.is_empty() {
            return String::new();
        }
        let time = time_util::string_to_time(&self.last_played_date, time_util::DEFAULT_FORMAT);
        if time == time_util::NOT_A_DATE_TIME {
            return String::new();
        }

        time_util::time_to_locale_string(time, "%x")
    }

    /// The `lastPlayedDateTime` binding (upstream 03b7455a): the date and
    /// time as gamelists write them (`20261107T095743`), which sorts by
    /// time (a grid's `sortBy`); `""` when none.
    #[must_use]
    pub fn last_played_date_time(&self) -> &str {
        let time = time_util::string_to_time(&self.last_played_date, time_util::DEFAULT_FORMAT);
        if self.last_played_date.is_empty() || time == time_util::NOT_A_DATE_TIME {
            return "";
        }

        &self.last_played_date
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts() {
        let mut info = GameCountInfo {
            visible_games: 3,
            total_games: 5,
            ..GameCountInfo::default()
        };
        assert_eq!(info.total_text(), "3 / 5");
        info.visible_games = 5;
        assert_eq!(info.total_text(), "5");

        assert_eq!(info.game_time_text(), None);
        info.play_time = 65;
        assert_eq!(info.game_time_text().unwrap(), "01:05");
        info.play_time = 3 * 3600 + 65;
        assert_eq!(info.game_time_text().unwrap(), "03:01:05");
        info.play_time = 2 * 86400 + 3 * 3600 + 65;
        assert_eq!(info.game_time_text().unwrap(), "02:03:01:05");

        assert_eq!(info.last_played_text(), "");
    }

    /// Batocera's definition of a game played: `toInteger(playcount) > 0`
    /// over the displayed games.
    #[test]
    fn games_played() {
        use crate::app::file_data::FileData;
        use crate::app::system_data::{SystemData, SystemEnvironmentData};
        use std::rc::Rc;

        let _lock = crate::core::test_lock::lock();
        let env = Rc::new(SystemEnvironmentData::default());
        let sys = SystemData::new_collection("t", "t", env.clone(), "t", false);
        let games: Vec<FileDataRef> = ["1", "0", "", "2x", " 3", "-1", "1.0"]
            .iter()
            .enumerate()
            .map(|(i, count)| {
                let g = FileData::new(FileType::Game, &format!("/r/{i}.nes"), &env, &sys);
                g.metadata
                    .borrow_mut()
                    .set("playcount", (*count).to_owned());
                g
            })
            .collect();
        let info = GameCountInfo::compute(&games, games.len());
        assert_eq!(info.games_played, 3);
        assert_eq!(info.play_count, 5);
    }
}
