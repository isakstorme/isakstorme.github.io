//! Stormefish for the play page, built for `wasm32-wasip1` by `build.sh`.
//!
//! WASI gives the standard library a clock and random numbers, so the engine
//! runs unchanged; `play/stormefish-worker.js` provides the few WASI functions
//! it needs. The module exports a small string interface, so no binding
//! generator is needed:
//!
//! - `input(len) -> ptr`: room for `len` bytes; write the game's moves there
//!   as comma-separated UCI moves.
//! - `state(len) -> ptr`, `engine(len, ms) -> ptr` and
//!   `engine_clock(len, time_ms, inc_ms) -> ptr`: read those moves and return a
//!   pointer to JSON, whose length `output_len()` gives. `state` gives the
//!   position, legal moves, result and move list. The other two give the
//!   engine's move as `{"move":"e2e4"}`: `engine` thinks for `ms`, and
//!   `engine_clock` plans its own time from its clock (time left and
//!   increment), as it does in timed games on Lichess.
//! - `new_game()`: forget the previous game's search table.
//!
//! A search blocks until it is done, so the page runs this in a Web Worker.

use std::cell::RefCell;
use std::sync::Arc;
use std::time::Duration;

use cozy_chess::util::{display_san_move, display_uci_move, parse_uci_move};
use cozy_chess::{BitBoard, Board, Color, Move, Piece, Rank, Square};
use stormefish::position::Position;
use stormefish::search::Searcher;
use stormefish::searched_book::SearchedBook;
use stormefish::time::Limits;

/// The openings that Stormefish also plays on Lichess: a copy of its `lichess/own.book`.
const BOOK: &str = include_str!("../own.book");

/// Search table size in MB: plenty for a few seconds, small enough for phones.
const HASH_MB: usize = 32;

/// Time set aside per move in timed games, for passing messages between the
/// page and the worker.
const OVERHEAD_MS: u64 = 30;

// The game's referee follows FIDE's Laws of Chess. The engine's own idea of
// draws (in Stormefish's search) is looser on purpose; here it must be exact.
// The referee uses cozy-chess, and the engine has its own board, `Position`.

fn all_moves(board: &Board) -> Vec<Move> {
    let mut all = Vec::new();
    board.generate_moves(|moves| {
        all.extend(moves);
        false
    });
    all
}

struct Game {
    board: Board,
    /// `repetition_key` of every earlier position, for the repetition rules.
    keys: Vec<u64>,
    /// Half-moves since the last capture or pawn move. cozy-chess's own
    /// counter stops at 100, which is too low for the 75-move rule.
    quiet: u32,
    sans: Vec<String>,
}

/// Squares of the same colour as a1.
const DARK_SQUARES: BitBoard = BitBoard(0xAA55_AA55_AA55_AA55);

/// Identifies a position for the repetition rules: pieces, side to move and
/// castling rights, and the en passant file only if an en passant capture is
/// legal (FIDE 9.2.3). cozy-chess records the file after every double pawn
/// push, so `hash()` alone would tell apart positions that are the same.
fn repetition_key(board: &Board) -> u64 {
    let Some(file) = board.en_passant() else {
        return board.hash_without_ep();
    };
    // The only pawn move that can reach this square is the en passant capture.
    let target = Square::new(file, Rank::Sixth.relative_to(board.side_to_move()));
    let pawns = board.colored_pieces(board.side_to_move(), Piece::Pawn);
    let mut capture = false;
    board.generate_moves_for(pawns, |moves| {
        capture |= moves.to.has(target);
        capture
    });
    if capture { board.hash() } else { board.hash_without_ep() }
}

/// A position where neither side can ever checkmate, so the game is drawn
/// (FIDE 5.2.2): kings alone, king and knight against king, or kings and any
/// bishops that all stand on squares of one colour.
fn dead_position(board: &Board) -> bool {
    let others = board.occupied() ^ board.pieces(Piece::King);
    let bishops = board.pieces(Piece::Bishop);
    if others.is_empty() || (others.len() == 1 && others == board.pieces(Piece::Knight)) {
        return true;
    }
    others == bishops && ((bishops & DARK_SQUARES).is_empty() || (bishops & !DARK_SQUARES).is_empty())
}

fn replay_from(start: Board, moves: &str) -> Option<Game> {
    let quiet = start.halfmove_clock() as u32;
    let mut game = Game { board: start, keys: Vec::new(), quiet, sans: Vec::new() };
    for text in moves.split(',').filter(|m| !m.is_empty()) {
        let mv = parse_uci_move(&game.board, text).ok().filter(|&m| game.board.is_legal(m))?;
        game.sans.push(display_san_move(&game.board, mv).to_string());
        game.keys.push(repetition_key(&game.board));
        let b = &game.board;
        // Castling is written as the king capturing its own rook.
        let capture = b.colors(!b.side_to_move()).has(mv.to);
        let pawn = b.piece_on(mv.from) == Some(Piece::Pawn);
        game.quiet = if capture || pawn { 0 } else { game.quiet + 1 };
        game.board.play(mv);
    }
    Some(game)
}

fn replay(moves: &str) -> Option<Game> {
    replay_from(Board::default(), moves)
}

/// The same game on the engine's own board, with the hash of every earlier position.
fn replay_for_engine(moves: &str) -> Option<(Position, Vec<u64>)> {
    let mut board = Position::default();
    let mut earlier = Vec::new();
    for text in moves.split(',').filter(|m| !m.is_empty()) {
        let mv = board.parse_move(text)?;
        earlier.push(board.hash());
        board.play(mv);
    }
    Some((board, earlier))
}

impl Game {
    /// How often the current position has occurred, including now.
    fn occurrences(&self) -> usize {
        let key = repetition_key(&self.board);
        1 + self.keys.iter().filter(|&&k| k == key).count()
    }

    /// The result ("1-0", "0-1", "1/2-1/2" or "*") and how it came about.
    /// Threefold repetition and the fifty-move rule do not end the game: a
    /// player may claim them (see `claim`). Fivefold repetition and the
    /// 75-move rule do (FIDE 9.6).
    fn result(&self) -> (&'static str, &'static str) {
        if all_moves(&self.board).is_empty() {
            return match (self.board.checkers().is_empty(), self.board.side_to_move()) {
                (true, _) => ("1/2-1/2", "Draw by stalemate"),
                (false, Color::White) => ("0-1", "Checkmate, Black wins"),
                (false, Color::Black) => ("1-0", "Checkmate, White wins"),
            };
        }
        if dead_position(&self.board) {
            ("1/2-1/2", "Draw: neither side can checkmate")
        } else if self.occurrences() >= 5 {
            ("1/2-1/2", "Draw by fivefold repetition")
        } else if self.quiet >= 150 {
            ("1/2-1/2", "Draw by the 75-move rule")
        } else {
            ("*", "")
        }
    }

    /// A draw either player may claim now (FIDE 9.2 and 9.3): "repetition"
    /// when the position has occurred three times, "fifty" after 50 moves by
    /// each side without a capture or pawn move, or "" for neither.
    fn claim(&self) -> &'static str {
        if self.result().0 != "*" {
            ""
        } else if self.occurrences() >= 3 {
            "repetition"
        } else if self.quiet >= 100 {
            "fifty"
        } else {
            ""
        }
    }

    fn json(&self) -> String {
        let quote = |items: Vec<String>| {
            items.iter().map(|s| format!("\"{s}\"")).collect::<Vec<_>>().join(",")
        };
        let (result, text) = self.result();
        let legal = if result == "*" { all_moves(&self.board) } else { Vec::new() };
        let legal = legal.iter().map(|&m| display_uci_move(&self.board, m).to_string()).collect();
        format!(
            r#"{{"fen":"{}","check":{},"result":"{result}","text":"{text}","claim":"{}","legal":[{}],"sans":[{}]}}"#,
            self.board,
            !self.board.checkers().is_empty(),
            self.claim(),
            quote(legal),
            quote(self.sans.clone())
        )
    }
}

struct Engine {
    searcher: Searcher,
    book: SearchedBook,
    input: Vec<u8>,
    output: String,
}

thread_local! {
    static ENGINE: RefCell<Engine> = RefCell::new(Engine {
        searcher: Searcher::new(HASH_MB, Arc::default()),
        book: SearchedBook::parse(BOOK).expect("own.book is valid"),
        input: Vec::new(),
        output: String::new(),
    });
}

/// Replays the moves in the input buffer and stores `respond`'s answer.
fn answer(len: usize, respond: impl FnOnce(&mut Engine, &str) -> String) -> *const u8 {
    ENGINE.with_borrow_mut(|engine| {
        let moves = String::from_utf8_lossy(&engine.input[..len.min(engine.input.len())]).into_owned();
        engine.output = respond(engine, &moves);
        engine.output.as_ptr()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn input(len: usize) -> *mut u8 {
    ENGINE.with_borrow_mut(|engine| {
        engine.input.resize(len, 0);
        engine.input.as_mut_ptr()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn state(len: usize) -> *const u8 {
    answer(len, |_, moves| match replay(moves) {
        Some(game) => game.json(),
        None => r#"{"error":"illegal move"}"#.to_owned(),
    })
}

/// The engine's move within `limits`: from the book, or from a search.
fn reply(len: usize, limits: Limits) -> *const u8 {
    answer(len, |engine, moves| {
        let (Some(game), Some((board, earlier))) = (replay(moves), replay_for_engine(moves)) else {
            return r#"{"error":"illegal move"}"#.to_owned();
        };
        if game.result().0 != "*" {
            return r#"{"move":""}"#.to_owned();
        }
        let mv = engine.book.pick(&board, &earlier);
        let mv = mv.or_else(|| engine.searcher.search(&board, &earlier, &limits));
        let mv = mv.map(|(mv, _)| mv.to_string()).unwrap_or_default();
        format!(r#"{{"move":"{mv}"}}"#)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn engine(len: usize, ms: u32) -> *const u8 {
    let ms = ms.clamp(10, 60_000) as u64;
    reply(len, Limits { movetime: Some(Duration::from_millis(ms)), ..Default::default() })
}

#[unsafe(no_mangle)]
pub extern "C" fn engine_clock(len: usize, time_ms: u32, inc_ms: u32) -> *const u8 {
    let clock = (Duration::from_millis(time_ms as u64), Duration::from_millis(inc_ms as u64));
    reply(
        len,
        Limits {
            clock: Some(clock),
            overhead: Duration::from_millis(OVERHEAD_MS),
            ..Default::default()
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn output_len() -> usize {
    ENGINE.with_borrow(|engine| engine.output.len())
}

#[unsafe(no_mangle)]
pub extern "C" fn new_game() {
    ENGINE.with_borrow_mut(|engine| engine.searcher.new_game());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board(fen: &str) -> Board {
        fen.parse().unwrap()
    }

    #[test]
    fn dead_positions() {
        let dead = |fen| dead_position(&board(fen));
        assert!(dead("8/8/4k3/8/8/8/4K3/8 w - - 0 1"));
        assert!(dead("8/8/4k3/8/8/2N5/4K3/8 w - - 0 1"));
        assert!(dead("8/8/4k3/8/8/2B5/4K3/8 w - - 0 1"));
        // Bishops on c1 and f8, both dark squares.
        assert!(dead("5b2/8/4k3/8/8/8/4K3/2B5 w - - 0 1"));
        // Opposite colours, two knights, or a pawn: checkmate is still possible.
        assert!(!dead("2b5/8/4k3/8/8/8/4K3/2B5 w - - 0 1"));
        assert!(!dead("8/8/4k3/8/8/2NN4/4K3/8 w - - 0 1"));
        assert!(!dead("8/8/4k3/8/8/8/4KP2/8 w - - 0 1"));
    }

    #[test]
    fn en_passant_counts_only_when_legal() {
        // After 1.e4 no black pawn can capture en passant.
        let b = replay("e2e4").unwrap().board;
        assert!(b.en_passant().is_some());
        assert_eq!(repetition_key(&b), b.hash_without_ep());
        // After 1.e4 a6 2.e5 d5, exd6 is legal.
        let b = replay("e2e4,a7a6,e4e5,d7d5").unwrap().board;
        assert_ne!(repetition_key(&b), b.hash_without_ep());
    }

    #[test]
    fn both_boards_agree() {
        // Castling on both sides, en passant and a promotion with capture.
        let moves = "e2e4,g8f6,e4e5,d7d5,e5d6,g7g6,d6c7,f8g7,c7b8n,e8g8,g1f3,b7b6,f1e2,c8b7,e1g1";
        for n in 0..=moves.split(',').count() {
            let part = moves.split(',').take(n).collect::<Vec<_>>().join(",");
            let game = replay(&part).unwrap();
            let (board, earlier) = replay_for_engine(&part).unwrap();
            assert_eq!(earlier.len(), n);
            let mut ours: Vec<String> = board.legal_moves().iter().map(|m| m.to_string()).collect();
            let mut theirs: Vec<String> = all_moves(&game.board)
                .iter()
                .map(|&m| display_uci_move(&game.board, m).to_string())
                .collect();
            ours.sort();
            theirs.sort();
            assert_eq!(ours, theirs, "after {part}");
        }
    }

    #[test]
    fn the_book_is_valid() {
        let book = SearchedBook::parse(BOOK).unwrap();
        assert!(book.pick(&Position::default(), &[]).is_some());
    }

    const SHUFFLE: &str = "g1f3,g8f6,f3g1,f6g8,";

    #[test]
    fn threefold_is_claimed_and_fivefold_ends_the_game() {
        let game = replay(&SHUFFLE.repeat(1)).unwrap();
        assert_eq!((game.result().0, game.claim()), ("*", ""));
        let game = replay(&SHUFFLE.repeat(2)).unwrap();
        assert_eq!((game.result().0, game.claim()), ("*", "repetition"));
        let game = replay(&SHUFFLE.repeat(4)).unwrap();
        assert_eq!(game.result(), ("1/2-1/2", "Draw by fivefold repetition"));
    }

    #[test]
    fn a_lost_en_passant_capture_makes_a_new_position() {
        // After 2...d5 White could take en passant; after the knight moves the
        // same pieces return without that right, so it is a different position.
        let start = "e2e4,a7a6,e4e5,d7d5,";
        let game = replay(&(start.to_owned() + &SHUFFLE.repeat(2))).unwrap();
        assert_eq!(game.claim(), "");
        let game = replay(&(start.to_owned() + &SHUFFLE.repeat(3))).unwrap();
        assert_eq!(game.claim(), "repetition");
    }

    #[test]
    fn fifty_moves_are_claimed_and_seventy_five_end_the_game() {
        let at = |quiet: u32| {
            let mut game = replay_from(board("8/8/4k3/8/8/2R5/4K3/8 w - - 0 80"), "").unwrap();
            game.quiet = quiet;
            game
        };
        assert_eq!((at(99).result().0, at(99).claim()), ("*", ""));
        assert_eq!((at(100).result().0, at(100).claim()), ("*", "fifty"));
        assert_eq!(at(150).result(), ("1/2-1/2", "Draw by the 75-move rule"));
    }

    #[test]
    fn the_move_counter_goes_past_100_and_resets() {
        let start = board("8/8/4k3/8/8/2R5/4K3/8 w - - 100 80");
        let game = replay_from(start.clone(), "c3c4,e6d6").unwrap();
        assert_eq!(game.quiet, 102);
        assert_eq!(game.board.halfmove_clock(), 100);
        let game = replay_from(board("8/8/4k3/8/8/2R5/4K3/2r5 w - - 100 80"), "c3c1").unwrap();
        assert_eq!(game.quiet, 0);
        // Castling is not a capture, though cozy-chess writes it as one.
        let game = replay_from(board("4k3/8/8/8/8/8/8/R3K2R w KQ - 100 80"), "e1g1").unwrap();
        assert_eq!(game.quiet, 101);
    }

    #[test]
    fn checkmate_on_the_last_move_beats_the_75_move_rule() {
        let mut game = replay_from(board("k7/8/1K6/8/8/8/8/7R w - - 99 120"), "h1h8").unwrap();
        game.quiet = 150;
        assert_eq!(game.result().0, "1-0");
    }
}
