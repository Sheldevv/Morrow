#include "tree_sitter/parser.h"

#include <stdbool.h>

// Morrow block comments nest (spec 01 §1.1). Line comments stay in the
// grammar as tokens; only the nesting rule needs a small scanner.
//
// Two external tokens are produced:
//   block_comment     /* ... */
//   doc_block_comment /** ... */ and /*! ... */

enum TokenType {
  BLOCK_COMMENT,
  LINE_BREAK,
};

void *tree_sitter_morrow_external_scanner_create(void) { return NULL; }

void tree_sitter_morrow_external_scanner_destroy(void *payload) {
  (void)payload;
}

unsigned tree_sitter_morrow_external_scanner_serialize(void *payload,
                                                       char *buffer) {
  (void)payload;
  (void)buffer;
  return 0;
}

void tree_sitter_morrow_external_scanner_deserialize(void *payload,
                                                     const char *buffer,
                                                     unsigned length) {
  (void)payload;
  (void)buffer;
  (void)length;
}

bool tree_sitter_morrow_external_scanner_scan(void *payload, TSLexer *lexer,
                                              const bool *valid_symbols) {
  (void)payload;

  if (valid_symbols[LINE_BREAK] &&
      (lexer->lookahead == '\n' || lexer->lookahead == '\r')) {
    // Consume a line break and the indentation of the next line. The parser
    // uses this only between match arms, so a leading-dot variant on a new
    // line cannot be mistaken for a field access on the previous arm's body.
    while (lexer->lookahead == '\n' || lexer->lookahead == '\r' ||
           lexer->lookahead == ' ' || lexer->lookahead == '\t') {
      lexer->advance(lexer, false);
    }
    lexer->mark_end(lexer);
    lexer->result_symbol = LINE_BREAK;
    return true;
  }

  if (!valid_symbols[BLOCK_COMMENT]) {
    return false;
  }
  if (lexer->lookahead != '/') {
    return false;
  }
  lexer->advance(lexer, false);
  if (lexer->lookahead != '*') {
    return false;
  }
  lexer->advance(lexer, false);

  unsigned depth = 1;
  while (depth > 0) {
    if (lexer->eof(lexer)) {
      return false;
    }
    if (lexer->lookahead == '/') {
      lexer->advance(lexer, false);
      if (lexer->lookahead == '*') {
        lexer->advance(lexer, false);
        depth += 1;
      }
    } else if (lexer->lookahead == '*') {
      lexer->advance(lexer, false);
      if (lexer->lookahead == '/') {
        lexer->advance(lexer, false);
        depth -= 1;
      }
    } else {
      lexer->advance(lexer, false);
    }
  }

  lexer->mark_end(lexer);
  lexer->result_symbol = BLOCK_COMMENT;
  return true;
}
