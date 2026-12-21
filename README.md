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
| `.github/workflows/pages.yml` | Builds the engine and publishes the site |

## The chess engine

`engine/` is a small Rust crate that wraps Stormefish for the play page. It
uses Stormefish unchanged, as a dependency pinned to a commit of its `main`
branch, and compiles it for WebAssembly (WASI). `play/stormefish-worker.js`
runs it in a Web Worker with one thread, so the page stays responsive while it
thinks, and supplies the clock and random numbers the engine needs.

`play/stormefish.wasm` is not in the repository: GitHub builds it when it
publishes the site. To update the engine, change `rev` in `engine/Cargo.toml` to
a newer Stormefish commit and open a pull request; merging it publishes the new
engine.

## Trying it locally

Browsers do not run WebAssembly workers from `file://` pages, so serve the
folder:

```sh
python3 -m http.server 8000
```

and open <http://localhost:8000/>. Build the engine first with
`engine/build.sh` (needs Rust; it adds the `wasm32-wasip1` target if missing).
