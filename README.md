# isakstorme.github.io

My personal website, served by GitHub Pages at <https://isakstorme.github.io/>.
Plain HTML, CSS and JavaScript, plus the chess engine compiled to WebAssembly.
`.github/workflows/pages.yml` builds the site on GitHub and publishes it on
every push to `main`; pull requests are built as a check.

| Path | What it is |
| --- | --- |
| `index.html` | Home page and project list |
| `play/` | Play against [Stormefish](https://github.com/isakstorme/stormefish), my chess engine, running in the browser |
| `assets/style.css` | Shared styles and the menu |
| `engine/` | Builds `play/stormefish.wasm` from the Stormefish source |
| `build.sh` | Builds the whole site into `_site/`, locally and on GitHub |
| `.github/workflows/pages.yml` | Runs `build.sh` and publishes the site |

## The chess engine

`engine/` is a small Rust crate that wraps Stormefish for the play page. It
uses Stormefish unchanged, as a dependency pinned to a commit of its `main`
branch, and compiles it for WebAssembly (WASI). `play/stormefish-worker.js`
runs it in a Web Worker with one thread, so the page stays responsive while it
thinks, and supplies the clock and random numbers the engine needs.

`play/stormefish.wasm` is not in the repository: GitHub builds it when it
publishes the site. To update the engine, change `rev` in `engine/Cargo.toml` to
a newer Stormefish commit, copy `lichess/own.book` from there to
`engine/own.book`, change the version in `play/index.html`, and open a pull
request; merging it publishes the new engine. `own.book` holds the openings that
the engine plays without thinking, as it does on Lichess.

## Building it locally

```sh
./build.sh            # builds the engine and the site into _site/
./build.sh --serve    # the same, then serves it at http://localhost:8000/
```

This is the same script GitHub runs when it publishes the site. It needs Rust
(<https://rustup.rs>); the script adds the `wasm32-wasip1` target if it is
missing. `--serve` needs Python 3. Browsers do not run the engine from
`file://` pages, which is why the site has to be served.
