/* Web Worker that runs the Morrow WebAssembly module off the browser main
   thread. The page sends { id, type, source, engine, stdin } messages and receives
   { id, result } or { id, error } replies. */
/* global MorrowWasm, importScripts */
importScripts('morrow-wasm.js');

let runtimePromise = null;

function loadRuntime() {
  if (!runtimePromise) {
    const wasmUrl = new URL('../wasm/morrow.wasm', self.location.href).href;
    runtimePromise = MorrowWasm.load(wasmUrl).catch((error) => {
      runtimePromise = null;
      throw error;
    });
  }
  return runtimePromise;
}

self.onmessage = async (event) => {
  const message = event.data || {};
  const id = message.id;
  try {
    const runtime = await loadRuntime();
    if (message.type === 'init') {
      self.postMessage({ id, ready: true });
      return;
    }
    const result = runtime.run(message.source, {
      engine: message.engine || 'vm',
      stdin: message.stdin || '',
    });
    self.postMessage({ id, result });
  } catch (error) {
    self.postMessage({ id, error: error && error.message ? error.message : String(error) });
  }
};
