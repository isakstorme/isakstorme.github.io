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
use cozy_chess::{Board, Color, GameStatus};
use stormefish::book::Book;
use stormefish::eval::insufficient_material;
use stormefish::search::{Searcher, all_moves};
use stormefish::time::Limits;

/// Search table size in MB: plenty for a few seconds, small enough for phones.
const HASH_MB: usize = 32;

/// Time set aside per move in timed games, for passing messages between the
/// page and the worker.
const OVERHEAD_MS: u64 = 30;

struct Game {
    board: Board,
    /// Hashes of all positions before the current one, for repetitions.
    earlier: Vec<u64>,
    sans: Vec<String>,
}

fn replay(moves: &str) -> Option<Game> {
    let mut game = Game { board: Board::default(), earlier: Vec::new(), sans: Vec::new() };
    for text in moves.split(',').filter(|m| !m.is_empty()) {
        let mv = parse_uci_move(&game.board, text).ok().filter(|&m| game.board.is_legal(m))?;
        game.sans.push(display_san_move(&game.board, mv).to_string());
        game.earlier.push(game.board.hash_without_ep());
        game.board.play(mv);
    }
    Some(game)
}

impl Game {
    fn result(&self) -> (&'static str, &'static str) {
        let key = self.board.hash_without_ep();
        match self.board.status() {
            GameStatus::Won if self.board.side_to_move() == Color::White => {
                ("0-1", "Checkmate, Black wins")
            }
            GameStatus::Won => ("1-0", "Checkmate, White wins"),
            GameStatus::Drawn if all_moves(&self.board).is_empty() => {
                ("1/2-1/2", "Draw by stalemate")
            }
            GameStatus::Drawn => ("1/2-1/2", "Draw by the fifty-move rule"),
            _ if insufficient_material(&self.board) => ("1/2-1/2", "Draw, not enough material"),
            _ if self.earlier.iter().filter(|&&k| k == key).count() >= 2 => {
                ("1/2-1/2", "Draw by repetition")
            }
            _ => ("*", ""),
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
            r#"{{"fen":"{}","check":{},"result":"{result}","text":"{text}","legal":[{}],"sans":[{}]}}"#,
            self.board,
            !self.board.checkers().is_empty(),
            quote(legal),
            quote(self.sans.clone())
        )
    }
}

struct Engine {
    searcher: Searcher,
    book: Book,
    input: Vec<u8>,
    output: String,
}

thread_local! {
    static ENGINE: RefCell<Engine> = RefCell::new(Engine {
        searcher: Searcher::new(HASH_MB, Arc::default()),
        book: Book::embedded(),
        input: Vec::new(),
        output: String::new(),
    });
}

/// Replays the moves in the input buffer and stores `respond`'s answer.
fn answer(len: usize, respond: impl FnOnce(&mut Engine, Option<Game>) -> String) -> *const u8 {
    ENGINE.with_borrow_mut(|engine| {
        let moves = String::from_utf8_lossy(&engine.input[..len.min(engine.input.len())]).into_owned();
        engine.output = respond(engine, replay(&moves));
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
    answer(len, |_, game| match game {
        Some(game) => game.json(),
        None => r#"{"error":"illegal move"}"#.to_owned(),
    })
}

/// The engine's move within `limits`: from the book, or from a search.
fn reply(len: usize, limits: Limits) -> *const u8 {
    answer(len, |engine, game| match game {
        Some(game) if game.result().0 == "*" => {
            let mv = engine.book.pick(&game.board).or_else(|| {
                engine.searcher.search(&game.board, &game.earlier, &limits).map(|r| r.0)
            });
            let mv = mv.map(|m| display_uci_move(&game.board, m).to_string()).unwrap_or_default();
            format!(r#"{{"move":"{mv}"}}"#)
        }
        Some(_) => r#"{"move":""}"#.to_owned(),
        None => r#"{"error":"illegal move"}"#.to_owned(),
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
