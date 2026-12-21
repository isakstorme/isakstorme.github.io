# isakstorme.github.io

My personal website, served by GitHub Pages at <https://isakstorme.github.io/>.
Plain HTML, CSS and JavaScript: no build step.

| Path | What it is |
| --- | --- |
| `index.html` | Home page and project list |
| `play/` | Play against [Stormefish](https://github.com/isakstorme/stormefish), my chess engine, running in the browser |
| `assets/style.css` | Shared styles and the menu |

## Updating the chess engine

`play/stormefish.wasm` and `play/stormefish-worker.js` are built from the
Stormefish repository. With both repositories in the same folder:

```sh
cd ../stormefish
scripts/build_wasm.sh ../isakstorme.github.io/play
```

Then commit the two files here. The engine runs in a Web Worker with one thread,
so the page stays responsive while it thinks.

## Trying it locally

Browsers do not run WebAssembly workers from `file://` pages, so serve the
folder:

```sh
python3 -m http.server 8000
```

and open <http://localhost:8000/>.
