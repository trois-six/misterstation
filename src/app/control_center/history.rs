//! The graphs' values kept from one card to the next: the second program,
//! which reads them while hidden, saves them, and every new card starts
//! with them (Batocera's file and format: a line per graph, its command, a
//! tab, the values).

use std::fmt::Write as _;
use std::path::PathBuf;

use super::model::{Kind, Model};

/// Where Batocera keeps it (a memory file system).
const PATH: &str = "/tmp/.batocera-resources/controlcenter-history";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File(pub PathBuf);

impl File {
    #[must_use]
    pub fn system() -> Self {
        Self(PATH.into())
    }

    /// Gives the graphs of `model` their values.
    pub fn load(&self, model: &mut Model) {
        let Ok(text) = std::fs::read_to_string(&self.0) else {
            return;
        };
        for (command, values) in text.lines().filter_map(|l| l.split_once('\t')) {
            for item in model.items.values_mut() {
                let template = item.value.map(|b| &model.bindings[b].template);
                if let Kind::Graph(graph) = &mut item.kind
                    && template.is_some_and(|t| t == command)
                {
                    graph.history.clear();
                    let values = values.split(' ').filter_map(|v| v.parse::<f32>().ok());
                    values.filter(|v| v.is_finite()).for_each(|v| graph.push(v));
                }
            }
        }
    }

    pub fn save(&self, model: &Model) {
        let mut text = String::new();
        for item in model.items.values() {
            let (Kind::Graph(graph), Some(b)) = (&item.kind, item.value) else {
                continue;
            };
            if graph.history.is_empty() {
                continue;
            }
            text.push_str(&model.bindings[b].template);
            text.push('\t');
            for value in &graph.history {
                let _ = write!(text, "{value} ");
            }
            text.push('\n');
        }
        let new = self.0.with_extension("new");
        // (the folder is made by `batocera-resources`: without it, none)
        let saved = std::fs::write(&new, text).and_then(|()| std::fs::rename(&new, &self.0));
        if let Err(e) = saved {
            log::debug!("ControlCenter: {}: {e}", self.0.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_values_come_back() {
        let dir = tempfile::tempdir().unwrap();
        let xml = dir.path().join("c.xml");
        let text = r#"<features><feature><graph display="${cpu}" history="3"/></feature>
            <feature><graph display="${gpu}"/></feature></features>"#;
        std::fs::write(&xml, text).unwrap();
        let load = || Model::load(xml.to_str().unwrap(), &str::to_owned, 100.0).unwrap();
        let values = |m: &Model| -> Vec<Vec<f32>> {
            m.items
                .values()
                .map(|i| match &i.kind {
                    Kind::Graph(g) => g.history.iter().copied().collect(),
                    _ => Vec::new(),
                })
                .collect()
        };
        let file = File(dir.path().join("history"));
        let mut model = load();
        file.load(&mut model);
        assert_eq!(values(&model), [[0.0; 0]; 2]);
        for v in ["1", "2.5", "3", "4"] {
            let _ = model.answer(0, v.to_owned());
        }
        file.save(&model);
        let text = std::fs::read_to_string(&file.0).unwrap();
        assert_eq!(text, "${cpu}\t2.5 3 4 \n");
        let mut again = load();
        file.load(&mut again);
        assert_eq!(values(&again), [vec![2.5, 3.0, 4.0], vec![]]);
        // no folder: nothing is kept
        File(dir.path().join("none/history")).save(&model);
    }
}
