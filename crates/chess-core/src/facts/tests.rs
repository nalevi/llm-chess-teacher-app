use shakmaty::{Color, Position, Role, Square};

use super::*;

fn facts(fen: &str) -> PositionFacts {
    GamePosition::from_fen(fen).unwrap().facts()
}

fn after(moves: &str) -> PositionFacts {
    let mut p = GamePosition::new();
    p.play_all(moves).unwrap();
    p.facts()
}

/// `(square, loss, defended)` of every hanging piece.
fn hanging(fen: &str) -> Vec<(String, i32, bool)> {
    facts(fen)
        .hanging
        .iter()
        .map(|h| (h.piece.square.to_string(), h.loss, h.defended))
        .collect()
}

/// `(pinned, pinned by, shielded)` squares.
fn pins(fen: &str) -> Vec<[String; 3]> {
    facts(fen)
        .pins
        .iter()
        .map(|p| [p.pinned, p.pinned_by, p.shielded].map(|x| x.square.to_string()))
        .collect()
}

fn names(squares: &[Square]) -> Vec<String> {
    squares.iter().map(ToString::to_string).collect()
}

#[test]
fn starting_position_is_quiet() {
    let f = after("");
    assert_eq!(f.phase, Phase::Opening);
    assert_eq!(f.material.balance, 0);
    assert!(f.material.white.bishop_pair);
    assert!(f.checkers.is_empty() && f.hanging.is_empty() && f.pins.is_empty());
    assert!(f.open_files.is_empty());
    for side in [Color::White, Color::Black] {
        let king = f.kings.get(side);
        assert!(king.may_castle_kingside && king.may_castle_queenside);
        assert_eq!(king.shield.len(), 3);
        assert!(king.attackers.is_empty() && king.files_without_pawn.is_empty());
        let pawns = f.pawns.get(side);
        assert!(pawns.passed.is_empty() && pawns.isolated.is_empty());
    }
}

#[test]
fn undefended_piece_hangs() {
    let fen = "4k3/8/8/3n4/8/8/8/3RK3 w - - 0 1";
    assert_eq!(hanging(fen), [("d5".into(), 3, false)]);
    let f = facts(fen);
    assert_eq!(f.hanging[0].attacker.square, Square::D1);
}

#[test]
fn defended_piece_does_not_hang_to_a_more_valuable_one() {
    // Rook takes knight, pawn takes rook.
    assert!(hanging("4k3/8/4p3/3n4/8/8/8/3RK3 w - - 0 1").is_empty());
    // An even trade is not a loss either.
    assert!(hanging("4k3/8/4p3/3n4/8/2N5/1P6/4K3 w - - 0 1").is_empty());
}

#[test]
fn defended_piece_hangs_to_a_cheaper_one() {
    // Pawn takes knight, pawn takes back.
    assert_eq!(
        hanging("4k3/8/4p3/3n4/4P3/8/8/4K3 w - - 0 1"),
        [("d5".into(), 2, true)]
    );
}

#[test]
fn pieces_lined_up_behind_each_other_count() {
    // Two rooks against one defender: RxR is not needed, the pawn falls.
    assert_eq!(
        hanging("3rk3/8/8/3p4/8/8/3R4/3RK3 w - - 0 1"),
        [("d5".into(), 1, true)]
    );
    // With one rook each, taking the pawn loses the exchange battle.
    assert!(hanging("3rk3/8/8/3p4/8/8/3R4/4K3 w - - 0 1").is_empty());
}

#[test]
fn the_better_of_two_equal_attackers_is_used() {
    // Both black rooks attack d4. The one on e4 also pins the knight, so taking
    // with it would let the knight take back.
    let f = facts("k2r4/8/8/8/3Pr3/8/4N3/4K3 b - - 0 1");
    assert_eq!(f.hanging.len(), 1);
    assert_eq!(f.hanging[0].attacker.square, Square::D8);
    assert_eq!((f.hanging[0].loss, f.hanging[0].defended), (1, false));
}

#[test]
fn pinned_defender_does_not_defend() {
    // The knight on e7 is pinned to the king, so it cannot recapture on d5.
    let fen = "4k3/4n3/8/3p4/8/8/6B1/K3R3 w - - 0 1";
    assert_eq!(hanging(fen), [("d5".into(), 1, false)]);
}

#[test]
fn pinned_attacker_does_not_attack() {
    // The knight on e4 is pinned and cannot take on f6.
    // It hangs itself, though.
    assert_eq!(
        hanging("4r1k1/8/5b2/8/4N3/8/8/4K3 w - - 0 1"),
        [("e4".into(), 3, false)]
    );
}

#[test]
fn king_cannot_take_a_defended_piece() {
    assert!(hanging("4k3/8/8/8/8/5p2/4p3/4K3 w - - 0 1").is_empty());
    assert_eq!(
        hanging("4k3/8/8/8/8/8/4p3/4K3 w - - 0 1"),
        [("e2".into(), 1, false)]
    );
}

#[test]
fn capture_with_promotion_counts_the_new_queen() {
    assert_eq!(
        hanging("1n5k/P7/8/8/8/8/8/K7 w - - 0 1"),
        [("b8".into(), 11, false)]
    );
}

#[test]
fn fork_with_check_shows_the_rook_hanging() {
    let f = facts("r3k3/2N5/8/8/8/8/8/4K3 b - - 0 1");
    assert_eq!(names(&[f.checkers[0].square]), ["c7"]);
    assert_eq!(f.hanging.len(), 1);
    assert_eq!(f.hanging[0].piece.square, Square::A8);
    assert_eq!(f.hanging[0].loss, 5);
}

#[test]
fn a_check_does_not_make_defended_pieces_hang() {
    // Black is in check from the bishop. Once that is answered, the pawn on c6
    // still protects the knight on d5.
    let fen = "4k3/8/2p5/3n3B/8/8/8/K2R4 b - - 0 1";
    assert!(hanging(fen).is_empty());
}

#[test]
fn in_check_only_captures_that_answer_it_count() {
    // White is in check from the rook on e8 and has no time for the queen on a5.
    // Black's threat to take the pawn on b4 stays.
    assert_eq!(
        hanging("k3r3/8/8/q7/1P6/8/8/4K3 w - - 0 1"),
        [("b4".into(), 1, false)]
    );
}

#[test]
fn finds_pins_to_king_and_queen() {
    assert_eq!(
        pins("4k3/4n3/8/8/8/8/8/K3R3 w - - 0 1"),
        [["e7", "e1", "e8"]]
    );
    assert_eq!(
        pins("3qk3/8/5n2/6B1/8/8/8/4K3 b - - 0 1"),
        [["f6", "g5", "d8"]]
    );
}

#[test]
fn leaves_out_pins_that_mean_nothing() {
    // Two pieces in between.
    assert!(pins("4k3/4n3/4p3/8/8/8/8/K3R3 w - - 0 1").is_empty());
    // The bishop can simply take the pinning one.
    assert!(pins("3qk3/4b3/8/6B1/8/8/8/4K3 b - - 0 1").is_empty());
    // A pawn in front of the queen.
    assert!(pins("3qk3/4p3/8/6B1/8/8/8/4K3 b - - 0 1").is_empty());
}

#[test]
fn describes_pawn_structure() {
    let f = facts("4k3/5ppp/8/P7/8/2P5/2P3PP/4K3 w - - 0 1");
    assert_eq!(names(&f.pawns.white.passed), ["c3", "a5"]);
    assert_eq!(names(&f.pawns.white.isolated), ["c2", "c3", "a5"]);
    assert_eq!(f.pawns.white.doubled_files, ['c']);
    assert_eq!(f.pawns.white.half_open_files, ['f']);
    assert_eq!(f.pawns.black.half_open_files, ['a', 'c']);
    assert_eq!(f.open_files, ['b', 'd', 'e']);
    assert!(f.pawns.black.passed.is_empty());
}

#[test]
fn a_pawn_beside_or_behind_does_not_stop_a_passed_pawn() {
    let f = facts("4k3/8/8/3Pp3/8/8/8/4K3 w - - 0 1");
    assert_eq!(names(&f.pawns.white.passed), ["d5"]);
    assert_eq!(names(&f.pawns.black.passed), ["e5"]);
}

#[test]
fn describes_king_safety() {
    // Castled White king that has lost its g-pawn, with a queen and rook near.
    let f = facts("r4rk1/ppp2ppp/8/8/7q/6r1/PPP2P1P/R2Q1RK1 w - - 0 1");
    let king = &f.kings.white;
    assert_eq!(names(&king.shield), ["f2", "h2"]);
    assert_eq!(king.files_without_pawn, ['g']);
    assert_eq!(
        king.attackers.iter().map(|p| p.role).collect::<Vec<_>>(),
        [Role::Rook, Role::Queen]
    );
    assert!(!king.may_castle_kingside && !king.may_castle_queenside);
}

#[test]
fn recognises_the_phase() {
    assert_eq!(after("e4 e5 Nf3 Nc6").phase, Phase::Opening);
    let middlegame = "r2q1rk1/ppp2ppp/2npbn2/2b1p3/2B1P3/2NPBN2/PPP2PPP/R2Q1RK1 w - - 0 1";
    assert_eq!(facts(middlegame).phase, Phase::Middlegame);
    assert_eq!(
        facts("4k3/pp3ppp/8/8/8/8/PP3PPP/R3K3 w - - 0 1").phase,
        Phase::Endgame
    );
}

#[test]
fn bishop_pair_needs_both_colours() {
    let f = facts("4k3/8/8/8/8/8/8/2B1KB2 w - - 0 1");
    assert!(f.material.white.bishop_pair);
    // Two bishops on dark squares after a promotion.
    let f = facts("4k3/8/8/8/8/8/3B4/2B1K3 w - - 0 1");
    assert_eq!(f.material.white.bishops, 2);
    assert!(!f.material.white.bishop_pair);
}

#[test]
fn finished_games_have_no_threats() {
    let f = after("f3 e5 g4 Qh4");
    assert_eq!(f.game_over, Some(GameOver::Checkmate));
    assert!(f.hanging.is_empty());
    assert_eq!(f.sentences()[0], "White is checkmated; the game is over.");
}

#[test]
fn sentences_say_who_can_act() {
    let can = facts("4k3/8/8/3n4/8/8/8/3RK3 w - - 0 1").sentences();
    assert!(
        can.contains(
            &"Black's knight on d5 is undefended: White, to move, can win about 3 points by \
          capturing with White's rook on d1, counting only captures on d5."
                .to_owned()
        )
    );
    let threatens = facts("4k3/8/8/3n4/8/8/8/3RK3 b - - 0 1").sentences();
    assert!(
        threatens
            .iter()
            .any(|s| s.contains("White threatens to win about 3 points"))
    );
}

#[test]
fn serialises_with_readable_names() {
    let f = facts("4k3/8/8/3n4/8/8/8/3RK3 w - - 0 1");
    let json = serde_json::to_value(&f).unwrap();
    assert_eq!(json["side_to_move"], "white");
    assert_eq!(json["phase"], "endgame");
    assert_eq!(
        json["hanging"][0]["piece"],
        serde_json::json!({"side": "black", "piece": "knight", "square": "d5"})
    );
    assert_eq!(json["kings"]["white"]["square"], "e1");
}

/// The same facts with colours swapped and the board turned upside down.
fn mirrored(f: &PositionFacts) -> PositionFacts {
    let piece = |p: PieceAt| PieceAt {
        side: !p.side,
        role: p.role,
        square: p.square.flip_vertical(),
    };
    let all = |ps: &[PieceAt]| ps.iter().map(|p| piece(*p)).collect::<Vec<_>>();
    let flip = |s: &[Square]| s.iter().map(|s| s.flip_vertical()).collect::<Vec<_>>();
    sorted(PositionFacts {
        side_to_move: !f.side_to_move,
        game_over: f.game_over,
        phase: f.phase,
        material: Material {
            white: f.material.black,
            black: f.material.white,
            balance: -f.material.balance,
        },
        checkers: all(&f.checkers),
        hanging: f
            .hanging
            .iter()
            .map(|h| Hanging {
                piece: piece(h.piece),
                attacker: piece(h.attacker),
                ..h.clone()
            })
            .collect(),
        pins: f
            .pins
            .iter()
            .map(|p| Pin {
                pinned: piece(p.pinned),
                pinned_by: piece(p.pinned_by),
                shielded: piece(p.shielded),
            })
            .collect(),
        pawns: Sides::new(|c| {
            let p = f.pawns.get(!c);
            PawnFacts {
                passed: flip(&p.passed),
                isolated: flip(&p.isolated),
                ..p.clone()
            }
        }),
        open_files: f.open_files.clone(),
        kings: Sides::new(|c| {
            let k = f.kings.get(!c);
            KingFacts {
                square: k.square.flip_vertical(),
                shield: flip(&k.shield),
                attackers: all(&k.attackers),
                ..k.clone()
            }
        }),
    })
}

/// Lists are in board order, which mirroring changes. The hanging attacker is
/// dropped, since the choice between two equal pieces depends on that order.
fn sorted(mut f: PositionFacts) -> PositionFacts {
    f.checkers.sort_by_key(|p| p.square);
    f.hanging.sort_by_key(|h| h.piece.square);
    for h in &mut f.hanging {
        h.attacker = h.piece;
    }
    f.pins
        .sort_by_key(|p| (p.pinned.square, p.pinned_by.square, p.shielded.square));
    for side in [&mut f.pawns.white, &mut f.pawns.black] {
        side.passed.sort();
        side.isolated.sort();
    }
    for king in [&mut f.kings.white, &mut f.kings.black] {
        king.shield.sort();
        king.attackers.sort_by_key(|p| p.square);
    }
    f
}

fn mirror_fen(position: &GamePosition) -> String {
    let fen = position.fen();
    let parts: Vec<&str> = fen.split(' ').collect();
    let swap = |s: &str| -> String {
        s.chars()
            .map(|c| {
                if c.is_ascii_uppercase() {
                    c.to_ascii_lowercase()
                } else {
                    c.to_ascii_uppercase()
                }
            })
            .collect()
    };
    let ranks: Vec<&str> = parts[0].split('/').rev().collect();
    let turn = if parts[1] == "w" { "b" } else { "w" };
    let castling = swap(parts[2]);
    // En passant does not affect the facts.
    format!("{} {turn} {castling} - 0 1", swap(&ranks.join("/")))
}

/// Plays pseudo-random games and checks what must hold in every position.
#[test]
fn holds_up_in_random_games() {
    let mut seed: u64 = 0x2545_F491_4F6C_DD1D;
    let mut random = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let (mut checked, mut captures) = (0, 0);
    for _ in 0..40 {
        let mut game = GamePosition::new();
        for _ in 0..120 {
            let legal = game.legal_moves();
            if legal.is_empty() {
                break;
            }
            game.play(&legal[random(legal.len())]).unwrap();

            let f = game.facts();
            let mirror = GamePosition::from_fen(&mirror_fen(&game)).unwrap().facts();
            assert_eq!(mirrored(&f), sorted(mirror), "{}", game.fen());
            assert!(!f.sentences().is_empty());

            // Whatever the side to move is said to win, it can legally take.
            for h in f.hanging.iter().filter(|h| h.piece.side != f.side_to_move) {
                let can_take = game
                    .chess()
                    .legal_moves()
                    .iter()
                    .any(|m| m.from() == Some(h.attacker.square) && m.to() == h.piece.square);
                assert!(can_take, "{h:?} in {}", game.fen());
                captures += 1;
            }
            checked += 1;
        }
    }
    // Make sure the loop really tested something.
    assert!(checked > 2000 && captures > 500, "{checked}, {captures}");
}
