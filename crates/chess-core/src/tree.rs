use std::iter::successors;

use serde::{Deserialize, Serialize};

use crate::{Color, GamePosition, MoveError, facts};

/// Names a position in one [`GameTree`]. Stays valid as the tree grows.
///
/// It means nothing in another tree, and the tree cannot notice that: whoever
/// replaces a game has to drop the IDs of the old one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NodeId(usize);

/// A game with its variations, and the position being looked at.
///
/// Moves are only ever added. Playing a different move from an earlier position
/// starts a variation and leaves the rest of the game as it was.
#[derive(Debug, Clone)]
pub struct GameTree {
    /// The first node is the starting position. Parents come before children.
    nodes: Vec<Node>,
    current: NodeId,
}

#[derive(Debug, Clone)]
struct Node {
    position: GamePosition,
    /// `None` for the starting position.
    played: Option<Played>,
    /// The first one continues the line, the others are variations.
    children: Vec<NodeId>,
    /// The child that was visited last, which is where "forward" leads.
    visited: Option<NodeId>,
}

#[derive(Debug, Clone)]
struct Played {
    parent: NodeId,
    san: String,
}

/// One move of a game, for showing a move list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TreeMove {
    pub id: NodeId,
    /// The position it was played in.
    pub parent: NodeId,
    pub san: String,
    /// Move number, the same for White's move and Black's reply.
    pub number: u32,
    #[serde(serialize_with = "facts::color")]
    pub side: Color,
    /// Continuations. The first one continues the line, the others are
    /// variations.
    pub children: Vec<NodeId>,
}

impl GameTree {
    /// Starts at the beginning of the position's history and takes that history
    /// as the main line. The position itself is the current one.
    pub fn new(position: &GamePosition) -> Self {
        let mut tree = Self {
            nodes: vec![Node {
                position: position.start(),
                played: None,
                children: Vec::new(),
                visited: None,
            }],
            current: NodeId(0),
        };
        for san in position.history() {
            tree.play(&san).expect("was legal when it was played");
        }
        tree
    }

    /// The starting position of the game.
    pub fn root(&self) -> NodeId {
        NodeId(0)
    }

    /// The position being looked at.
    pub fn current(&self) -> NodeId {
        self.current
    }

    /// The current position, with the moves of its own line as history.
    pub fn position(&self) -> &GamePosition {
        &self.node(self.current).position
    }

    /// Plays a move, given as SAN or UCI, in the current position and goes to
    /// the result. A move that is already in the tree is not added again.
    pub fn play(&mut self, input: &str) -> Result<NodeId, MoveError> {
        let mut position = self.position().clone();
        let san = position.play(input)?;
        let children = &self.node(self.current).children;
        let id = children
            .iter()
            .copied()
            .find(|&child| self.san(child) == Some(&san))
            .unwrap_or_else(|| self.add(position, san));
        self.visit(id);
        Ok(id)
    }

    /// Goes to any position of the game. Returns `false` and stays where it is
    /// if there is no such position.
    pub fn go_to(&mut self, id: NodeId) -> bool {
        let known = id.0 < self.nodes.len();
        if known {
            self.visit(id);
        }
        known
    }

    /// Takes one step towards the start. Returns `false` if already there.
    pub fn back(&mut self) -> bool {
        let parent = self.parent(self.current);
        if let Some(parent) = parent {
            self.current = parent;
        }
        parent.is_some()
    }

    /// Takes one step along the line that was looked at last, or else along the
    /// first continuation. Returns `false` at the end of a line.
    pub fn forward(&mut self) -> bool {
        let next = self.next(self.current);
        if let Some(next) = next {
            self.current = next;
        }
        next.is_some()
    }

    /// Goes to the starting position. "Forward" then leads back along the same
    /// line.
    pub fn to_start(&mut self) {
        self.current = self.root();
    }

    /// Goes forward to the end of the line.
    pub fn to_end(&mut self) {
        while self.forward() {}
    }

    /// The first continuations of the starting position. All other moves can be
    /// reached through [`TreeMove::children`].
    pub fn first_moves(&self) -> &[NodeId] {
        &self.node(self.root()).children
    }

    /// Every move of the game and its variations. A move comes after the one it
    /// follows; otherwise the order is the one in which they were added.
    pub fn moves(&self) -> Vec<TreeMove> {
        self.nodes
            .iter()
            .enumerate()
            .filter_map(|(index, node)| {
                let Played { parent, san } = node.played.as_ref()?;
                let before = &self.node(*parent).position;
                Some(TreeMove {
                    id: NodeId(index),
                    parent: *parent,
                    san: san.clone(),
                    number: before.move_number(),
                    side: before.turn(),
                    children: node.children.clone(),
                })
            })
            .collect()
    }

    fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.0]
    }

    fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.node(id).played.as_ref().map(|p| p.parent)
    }

    fn san(&self, id: NodeId) -> Option<&String> {
        self.node(id).played.as_ref().map(|p| &p.san)
    }

    fn next(&self, id: NodeId) -> Option<NodeId> {
        let node = self.node(id);
        node.visited.or_else(|| node.children.first().copied())
    }

    /// Adds a move after the current position.
    fn add(&mut self, position: GamePosition, san: String) -> NodeId {
        let id = NodeId(self.nodes.len());
        let parent = self.current;
        self.nodes.push(Node {
            position,
            played: Some(Played { parent, san }),
            children: Vec::new(),
            visited: None,
        });
        self.nodes[parent.0].children.push(id);
        id
    }

    /// Goes to a node and makes "forward" lead back to it from everywhere on
    /// the way.
    fn visit(&mut self, id: NodeId) {
        self.current = id;
        let path: Vec<NodeId> = successors(Some(id), |&id| self.parent(id)).collect();
        for step in path.windows(2) {
            self.nodes[step[1].0].visited = Some(step[0]);
        }
    }
}

impl Default for GameTree {
    /// A new game.
    fn default() -> Self {
        Self::new(&GamePosition::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(tree: &mut GameTree, moves: &str) -> NodeId {
        for m in moves.split(' ') {
            tree.play(m).unwrap();
        }
        tree.current()
    }

    fn line(tree: &GameTree) -> String {
        tree.position().history().join(" ")
    }

    #[test]
    fn steps_through_a_game() {
        let mut tree = GameTree::default();
        assert!(!tree.back());
        assert!(!tree.forward());

        play(&mut tree, "e4 e5 Nf3");
        assert!(!tree.forward());
        assert!(tree.back());
        assert_eq!(line(&tree), "e4 e5");
        assert!(tree.forward());
        assert_eq!(line(&tree), "e4 e5 Nf3");

        tree.to_start();
        assert_eq!(tree.current(), tree.root());
        assert_eq!(line(&tree), "");
        tree.to_end();
        assert_eq!(line(&tree), "e4 e5 Nf3");
    }

    #[test]
    fn a_different_move_starts_a_variation() {
        let mut tree = GameTree::default();
        let main = play(&mut tree, "e4 e5 Nf3");
        tree.back();
        let variation = play(&mut tree, "Bc4 Nf6");
        assert_eq!(line(&tree), "e4 e5 Bc4 Nf6");

        assert!(tree.go_to(main));
        assert_eq!(line(&tree), "e4 e5 Nf3");
        assert!(tree.go_to(variation));
        assert_eq!(line(&tree), "e4 e5 Bc4 Nf6");
        // The engine gets the moves of this line only.
        assert_eq!(
            tree.position().uci_command(),
            "position startpos moves e2e4 e7e5 f1c4 g8f6"
        );
    }

    #[test]
    fn forward_returns_to_the_line_looked_at_last() {
        let mut tree = GameTree::default();
        let main = play(&mut tree, "e4 e5 Nf3 Nc6");
        tree.to_start();
        play(&mut tree, "e4 c5 Nf3");
        tree.to_start();
        tree.to_end();
        assert_eq!(line(&tree), "e4 c5 Nf3");

        tree.go_to(main);
        tree.to_start();
        tree.to_end();
        assert_eq!(line(&tree), "e4 e5 Nf3 Nc6");
    }

    #[test]
    fn known_moves_are_not_added_again() {
        let mut tree = GameTree::default();
        let first = play(&mut tree, "e4 e5");
        tree.to_start();
        assert_eq!(play(&mut tree, "e2e4 e7e5"), first);
        assert_eq!(tree.moves().len(), 2);
    }

    #[test]
    fn mistakes_change_nothing() {
        let mut tree = GameTree::default();
        let here = play(&mut tree, "e4");
        assert!(matches!(tree.play("Ke3"), Err(MoveError::Illegal { .. })));
        assert!(!tree.go_to(NodeId(99)));
        assert_eq!(tree.current(), here);
        assert_eq!(tree.moves().len(), 1);
    }

    #[test]
    fn takes_over_the_history_of_a_position() {
        // Black moves first, at move 5.
        let fen = "4k3/4p3/8/8/8/8/4P3/4K3 b - - 0 5";
        let mut position = GamePosition::from_fen(fen).unwrap();
        position.play_all("e5 e4 Ke7").unwrap();
        let mut tree = GameTree::new(&position);
        assert_eq!(tree.position().uci_command(), position.uci_command());

        let numbers: Vec<_> = tree.moves().iter().map(|m| (m.number, m.side)).collect();
        let expected = [(5, Color::Black), (6, Color::White), (6, Color::Black)];
        assert_eq!(numbers, expected);
        tree.to_start();
        assert_eq!(tree.position().fen(), fen);
    }

    #[test]
    fn lists_moves_with_their_variations() {
        let mut tree = GameTree::default();
        play(&mut tree, "e4 e5");
        tree.back();
        play(&mut tree, "c5");
        assert_eq!(tree.first_moves(), [NodeId(1)]);
        assert_eq!(
            serde_json::to_value(tree.moves()).unwrap(),
            serde_json::json!([
                { "id": 1, "parent": 0, "san": "e4", "number": 1, "side": "white", "children": [2, 3] },
                { "id": 2, "parent": 1, "san": "e5", "number": 1, "side": "black", "children": [] },
                { "id": 3, "parent": 1, "san": "c5", "number": 1, "side": "black", "children": [] },
            ])
        );
    }
}
