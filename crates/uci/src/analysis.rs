use chess_core::GamePosition;
use serde::Serialize;

use crate::{
    protocol::Info,
    score::{Score, Wdl},
};

/// What the engine thinks of one position. Scores are from White's point of view.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Analysis {
    pub fen: String,
    pub depth: u32,
    pub nodes: u64,
    pub nodes_per_second: u64,
    /// Best line first. Never empty.
    pub lines: Vec<AnalysisLine>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AnalysisLine {
    pub depth: u32,
    pub score: Score,
    /// Win, draw and loss chances, if the engine provides them.
    pub wdl: Option<Wdl>,
    /// Moves in SAN. Never empty; every move has been checked to be legal.
    pub san: Vec<String>,
    /// The same moves in UCI notation.
    pub uci: Vec<String>,
}

/// Assembles engine output into [`Analysis`] values.
///
/// With several lines, the engine reports them one by one, best first. A set is
/// only used once it is complete, so lines from different iterations are not
/// mixed up.
pub(crate) struct Collector {
    position: GamePosition,
    expected_lines: usize,
    building: Vec<Info>,
    complete: Vec<Info>,
}

impl Collector {
    pub fn new(position: GamePosition, expected_lines: usize) -> Self {
        Self {
            position,
            expected_lines,
            building: Vec::new(),
            complete: Vec::new(),
        }
    }

    /// Returns true when this completed a set of lines.
    pub fn push(&mut self, info: Info) -> bool {
        if info.is_bound || info.score.is_none() || info.pv.is_empty() {
            return false;
        }
        let rank = info.multipv.unwrap_or(1) as usize;
        if rank == 1 {
            self.building.clear();
        }
        if rank != self.building.len() + 1 {
            return false;
        }
        self.building.push(info);
        if self.building.len() < self.expected_lines {
            return false;
        }
        self.complete = std::mem::take(&mut self.building);
        true
    }

    /// The latest complete set, or a partial one if nothing better exists.
    pub fn snapshot(&self) -> Option<Analysis> {
        let infos = if self.complete.is_empty() {
            &self.building
        } else {
            &self.complete
        };
        let lines: Vec<AnalysisLine> = infos.iter().filter_map(|i| self.line(i)).collect();
        let first = infos.first()?;
        Some(Analysis {
            fen: self.position.fen(),
            depth: lines.first()?.depth,
            nodes: infos.iter().filter_map(|i| i.nodes).max().unwrap_or(0),
            nodes_per_second: first.nps.unwrap_or(0),
            lines,
        })
    }

    fn line(&self, info: &Info) -> Option<AnalysisLine> {
        let san = self.position.uci_line_to_san(&info.pv);
        if san.is_empty() {
            return None;
        }
        let side = self.position.turn();
        Some(AnalysisLine {
            depth: info.depth.unwrap_or(0),
            score: info.score?.for_white(side),
            wdl: info.wdl.map(|w| w.for_white(side)),
            uci: info.pv[..san.len()].to_vec(),
            san,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(rank: u32, depth: u32, cp: i32, pv: &[&str]) -> Info {
        Info {
            depth: Some(depth),
            multipv: Some(rank),
            score: Some(Score::Centipawns(cp)),
            pv: pv.iter().map(|m| (*m).to_owned()).collect(),
            ..Info::default()
        }
    }

    #[test]
    fn publishes_only_complete_sets() {
        let mut c = Collector::new(GamePosition::new(), 2);
        assert!(!c.push(info(1, 5, 30, &["e2e4"])));
        assert!(c.push(info(2, 5, 20, &["d2d4"])));
        // The next iteration has started but is incomplete.
        assert!(!c.push(info(1, 6, 90, &["g1f3"])));

        let a = c.snapshot().unwrap();
        assert_eq!(a.depth, 5);
        assert_eq!(a.lines[0].san, ["e4"]);
        assert_eq!(a.lines[1].san, ["d4"]);
    }

    #[test]
    fn falls_back_to_a_partial_set() {
        let mut c = Collector::new(GamePosition::new(), 3);
        c.push(info(1, 1, 30, &["e2e4"]));
        assert_eq!(c.snapshot().unwrap().lines.len(), 1);
    }

    #[test]
    fn ignores_bounds() {
        let mut c = Collector::new(GamePosition::new(), 1);
        c.push(Info {
            is_bound: true,
            ..info(1, 8, 500, &["e2e4"])
        });
        assert!(c.snapshot().is_none());
    }

    #[test]
    fn scores_are_for_whites_view() {
        let mut p = GamePosition::new();
        p.play("e4").unwrap();
        let mut c = Collector::new(p, 1);
        c.push(info(1, 8, 40, &["e7e5"]));
        assert_eq!(c.snapshot().unwrap().lines[0].score, Score::Centipawns(-40));
    }

    #[test]
    fn drops_illegal_moves_from_lines() {
        let mut c = Collector::new(GamePosition::new(), 1);
        c.push(info(1, 8, 40, &["e2e4", "e2e4"]));
        let line = &c.snapshot().unwrap().lines[0];
        assert_eq!(line.san, ["e4"]);
        assert_eq!(line.uci, ["e2e4"]);

        c.push(info(1, 9, 40, &["e7e5"]));
        assert!(c.snapshot().is_none());
    }
}
