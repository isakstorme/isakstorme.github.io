// Runs Stormefish (stormefish.wasm, built by engine/build.sh) in a Web Worker,
// so the page stays responsive while it thinks. Post {id, kind, moves, ms,
// clock}: kind "state" or "engine" (moves: comma-separated UCI moves; ms: the
// thinking time, or clock: [ms left, increment in ms] to let the engine plan
// its own time) or "new" (forget the previous game). The reply is {id, result} with
// the parsed JSON answer, or {id, error}.

let memory;
// Read memory.buffer anew each time: it is replaced when the memory grows.
const view = () => new DataView(memory.buffer);

// The few WASI functions the Rust standard library needs here.
const wasi = {
  clock_time_get(id, _precision, out) {
    const ms = id === 0 ? Date.now() : performance.now();
    view().setBigUint64(out, BigInt(Math.round(ms * 1e6)), true);
    return 0;
  },
  random_get(buf, len) {
    for (let i = 0; i < len; i += 65536) {
      crypto.getRandomValues(new Uint8Array(memory.buffer, buf + i, Math.min(65536, len - i)));
    }
    return 0;
  },
  environ_sizes_get(count, size) {
    view().setUint32(count, 0, true);
    view().setUint32(size, 0, true);
    return 0;
  },
  environ_get: () => 0,
  fd_write(_fd, iovs, count, written) {
    // Output is not shown anywhere; report it as written.
    let n = 0;
    for (let i = 0; i < count; i++) n += view().getUint32(iovs + 8 * i + 4, true);
    view().setUint32(written, n, true);
    return 0;
  },
  proc_exit(code) {
    throw new Error("engine exited with code " + code);
  },
};

const imports = { wasi_snapshot_preview1: wasi };
const url = new URL("stormefish.wasm", self.location.href);
// Streaming needs the server to send .wasm as application/wasm; otherwise
// fall back to loading the whole file first.
const ready = WebAssembly.instantiateStreaming(fetch(url), imports)
  .catch(() => fetch(url).then(r => r.arrayBuffer()).then(b => WebAssembly.instantiate(b, imports)))
  .then(({ instance }) => {
    memory = instance.exports.memory;
    return instance.exports;
  });

const encoder = new TextEncoder(), decoder = new TextDecoder();

self.onmessage = async ({ data: { id, kind, moves = "", ms = 1000, clock = null } }) => {
  try {
    const wasm = await ready;
    if (kind === "new") {
      wasm.new_game();
      self.postMessage({ id, result: {} });
      return;
    }
    const bytes = encoder.encode(moves);
    // Call input() before reading memory.buffer: it may grow the memory.
    const at = wasm.input(bytes.length);
    new Uint8Array(memory.buffer, at, bytes.length).set(bytes);
    const ptr = kind !== "engine" ? wasm.state(bytes.length)
      : clock ? wasm.engine_clock(bytes.length, Math.max(1, Math.round(clock[0])), Math.round(clock[1]))
      : wasm.engine(bytes.length, ms);
    const json = decoder.decode(new Uint8Array(memory.buffer, ptr, wasm.output_len()));
    self.postMessage({ id, result: JSON.parse(json) });
  } catch (e) {
    self.postMessage({ id, error: String(e) });
  }
};
