// Runs Stormefish (stormefish.wasm, next to this file) in a Web Worker, so
// the page stays responsive while it thinks. Post {id, kind, moves, ms}:
// kind "state" or "engine", moves comma-separated UCI moves, ms the thinking
// time for "engine". The reply is {id, result} with the parsed JSON answer,
// or {id, error}. kind "new" forgets the previous game.
const imports = { env: { stormefish_now: () => performance.now() } };
const url = new URL("stormefish.wasm", self.location.href);
// Streaming needs the server to send .wasm as application/wasm; otherwise
// fall back to loading the whole file first.
const ready = WebAssembly.instantiateStreaming(fetch(url), imports)
  .catch(() => fetch(url).then(r => r.arrayBuffer()).then(b => WebAssembly.instantiate(b, imports)))
  .then(({ instance }) => instance.exports);

const encoder = new TextEncoder(), decoder = new TextDecoder();

self.onmessage = async ({ data: { id, kind, moves = "", ms = 1000 } }) => {
  try {
    const wasm = await ready;
    if (kind === "new") {
      wasm.new_game();
      self.postMessage({ id, result: {} });
      return;
    }
    const bytes = encoder.encode(moves);
    // Call input() before reading memory.buffer: it may grow the memory,
    // which replaces the buffer.
    const at = wasm.input(bytes.length);
    new Uint8Array(wasm.memory.buffer, at, bytes.length).set(bytes);
    const ptr = kind === "engine" ? wasm.engine(bytes.length, ms) : wasm.state(bytes.length);
    const json = decoder.decode(new Uint8Array(wasm.memory.buffer, ptr, wasm.output_len()));
    self.postMessage({ id, result: JSON.parse(json) });
  } catch (e) {
    self.postMessage({ id, error: String(e) });
  }
};
