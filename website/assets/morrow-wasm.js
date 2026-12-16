/* WebAssembly bridge for the Morrow playground.
   The compiler exports a small C ABI:
     morrow_alloc(len) -> ptr
     morrow_free(ptr, len)
     morrow_run(ptr, len)
     morrow_run_engine(ptr, len, engine)
     morrow_run_engine_with_input(ptr, len, engine, stdin_ptr, stdin_len)
     morrow_result_ptr() -> ptr
     morrow_result_len() -> len
   Engine 0 is the interpreter, 1 is the bytecode VM and 2 generates native C.
   The result is a UTF-8 JSON object. The source buffer stays owned by the
   caller, and each run replaces the result buffer. */
(function (root) {
  'use strict';

  function createRuntime(instance) {
    const wasm = instance && instance.exports ? instance.exports : instance;
    if (!wasm || typeof wasm.morrow_run !== 'function' || !wasm.memory) {
      throw new Error('The Morrow compiler module is missing its expected exports.');
    }
    const encoder = new TextEncoder();
    const decoder = new TextDecoder();

    const engineIds = { interpreter: 0, vm: 1, native: 2 };

    function run(source, options = {}) {
      const engine = String(options.engine || 'interpreter');
      if (!(engine in engineIds)) {
        throw new Error(`Unknown Morrow execution engine: ${engine}`);
      }
      const bytes = encoder.encode(String(source ?? ''));
      const inputBytes = encoder.encode(String(options.stdin ?? options.input ?? ''));
      let pointer = 0;
      if (bytes.length > 0) {
        pointer = wasm.morrow_alloc(bytes.length) >>> 0;
        new Uint8Array(wasm.memory.buffer, pointer, bytes.length).set(bytes);
      }
      let inputPointer = 0;
      if (inputBytes.length > 0) {
        inputPointer = wasm.morrow_alloc(inputBytes.length) >>> 0;
        new Uint8Array(wasm.memory.buffer, inputPointer, inputBytes.length).set(inputBytes);
      }
      try {
        if (typeof wasm.morrow_run_engine_with_input === 'function') {
          wasm.morrow_run_engine_with_input(
            pointer,
            bytes.length,
            engineIds[engine],
            inputPointer,
            inputBytes.length,
          );
        } else if (inputBytes.length > 0) {
          throw new Error('This Morrow compiler module does not support standard input.');
        } else if (typeof wasm.morrow_run_engine === 'function') {
          wasm.morrow_run_engine(pointer, bytes.length, engineIds[engine]);
        } else if (engine === 'interpreter') {
          wasm.morrow_run(pointer, bytes.length);
        } else {
          throw new Error('This Morrow compiler module does not support execution engines.');
        }
      } finally {
        if (bytes.length > 0) wasm.morrow_free(pointer, bytes.length);
        if (inputBytes.length > 0) wasm.morrow_free(inputPointer, inputBytes.length);
      }
      const resultPointer = wasm.morrow_result_ptr() >>> 0;
      const resultLength = wasm.morrow_result_len() >>> 0;
      if (!resultLength) throw new Error('The Morrow compiler returned an empty result.');
      const data = new Uint8Array(wasm.memory.buffer, resultPointer, resultLength).slice();
      return JSON.parse(decoder.decode(data));
    }

    return { run };
  }

  async function load(url) {
    let response;
    try {
      response = await fetch(url);
    } catch (error) {
      throw new Error(`Could not load the Morrow compiler: ${error.message}`);
    }
    if (!response.ok) {
      throw new Error(`Could not load the Morrow compiler (${response.status}).`);
    }
    const bytes = await response.arrayBuffer();
    let instance;
    try {
      ({ instance } = await WebAssembly.instantiate(bytes, {}));
    } catch (error) {
      throw new Error(`The Morrow compiler is not valid WebAssembly: ${error.message}`);
    }
    return createRuntime(instance);
  }

  root.MorrowWasm = { createRuntime, load };
})(typeof globalThis !== 'undefined' ? globalThis : this);
