'use strict';

// LSP base protocol framing: `Content-Length: N\r\n\r\n` then N bytes of UTF-8
// JSON. The length counts bytes, not characters, so a message with non-ASCII
// text must be encoded before its length is measured.

/**
 * Encode one JSON-RPC message as an LSP frame.
 * @param {unknown} message
 * @returns {Buffer}
 */
function encodeMessage(message) {
  const body = Buffer.from(JSON.stringify(message), 'utf8');
  const header = Buffer.from(`Content-Length: ${body.length}\r\n\r\n`, 'ascii');
  return Buffer.concat([header, body]);
}

/**
 * Incremental decoder for LSP frames. Feed it stdout chunks; it returns every
 * complete JSON-RPC message and keeps any partial frame for the next chunk.
 */
class MessageDecoder {
  constructor() {
    /** @type {Buffer} */
    this.buffer = Buffer.alloc(0);
  }

  /**
   * @param {Buffer|Uint8Array|string} chunk
   * @returns {object[]}
   */
  push(chunk) {
    const bytes = Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk);
    this.buffer = Buffer.concat([this.buffer, bytes]);
    const messages = [];

    for (;;) {
      const headerEnd = this.buffer.indexOf('\r\n\r\n');
      if (headerEnd < 0) {
        break;
      }
      const header = this.buffer.subarray(0, headerEnd).toString('ascii');
      const lengthMatch = /(?:^|\r\n)Content-Length:\s*(\d+)/i.exec(header);
      if (!lengthMatch) {
        // A frame with no length is unusable. Skip its header and continue; a
        // well-behaved server never sends one.
        this.buffer = this.buffer.subarray(headerEnd + 4);
        continue;
      }
      const length = Number.parseInt(lengthMatch[1], 10);
      const bodyStart = headerEnd + 4;
      if (this.buffer.length < bodyStart + length) {
        break;
      }
      const body = this.buffer.subarray(bodyStart, bodyStart + length).toString('utf8');
      this.buffer = this.buffer.subarray(bodyStart + length);
      try {
        messages.push(JSON.parse(body));
      } catch {
        // Ignore a malformed body instead of breaking the whole stream.
      }
    }

    return messages;
  }
}

module.exports = { encodeMessage, MessageDecoder };
