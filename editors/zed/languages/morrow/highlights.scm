; Morrow syntax highlighting for Zed.
;
; Capture names follow the standard tree-sitter / Zed set so that themes apply
; without a special theme entry.

; ------------------------------------------------------------------ comments

(comment) @comment
(doc_comment) @comment.doc
(block_comment) @comment
(doc_block_comment) @comment.doc

; ------------------------------------------------------------------- strings

(string) @string
(multiline_string) @string
(raw_string) @string
(byte_string) @string
(char_literal) @character
(escape_sequence) @string.escape
(format_specification) @string.special
(interpolation_text) @string
(escaped_interpolation_text) @string

; ------------------------------------------------------------------- literals

(number) @number
(boolean_literal) @constant.builtin
(null_literal) @constant.builtin

; ------------------------------------------------------------------- keywords

[
  "alias"
  "as"
  "break"
  "catch"
  "class"
  "comptime"
  "constructor"
  "const"
  "continue"
  "defer"
  "distinct"
  "dyn"
  "else"
  "ensures"
  "data"
  "enum"
  "extend"
  "extern"
  "fn"
  "for"
  "if"
  "import"
  "in"
  "init"
  "let"
  "loop"
  "map"
  "match"
  "move"
  "mut"
  "pure"
  "region"
  "requires"
  "return"
  "scope"
  "static"
  "throw"
  "throws"
  "trait"
  "type"
  "unsafe"
  "use"
  "var"
  "view"
  "where"
  "while"
] @keyword

["pub" "package"] @keyword.modifier

; --------------------------------------------------------------- declarations

(function_declaration
  name: (identifier) @function)

(function_signature
  name: (identifier) @function)

(type_declaration
  name: (identifier) @type)

(enum_declaration
  name: (identifier) @type)

(trait_declaration
  name: (identifier) @type)

(opaque_type
  name: (identifier) @type)

(extend_declaration
  target: (type (path_type (identifier) @type)))

(type_parameters
  (type_parameter (identifier) @type.parameter))

(const_declaration
  name: (identifier) @constant)

(static_declaration
  name: (identifier) @constant)

(trait_const_item
  name: (identifier) @constant)

(trait_type_item
  name: (identifier) @type)

(enum_variant
  name: (identifier) @constant)

(variant_expression
  variant: (identifier) @constant)

(variant_pattern
  variant: (identifier) @constant)

(variant_payload
  name: (identifier) @property)

(record_field
  name: (field_name) @property)

(field_initializer
  name: (identifier) @property)

(field_initializer
  name: (string) @property)

(field_suffix
  field: (identifier) @property)

(field_pattern
  name: (identifier) @property)

(argument
  name: (identifier) @property)

(attribute
  name: (identifier) @attribute)

(method_suffix
  method: (identifier) @function.method)

; ------------------------------------------------------------------ functions

(postfix_expression
  (primary_expression (identifier) @function.call)
  (call_suffix))

(generic_call_expression
  function: (path_expression (identifier) @function.call))

(panic_expression
  "panic" @function.builtin)

((identifier) @function.builtin
  (#match? @function.builtin "^(print|eprintln|panic|assert)$"))

; ------------------------------------------------------------------ variables

(parameter
  name: (identifier) @variable.parameter)

(closure_parameter
  name: (identifier) @variable.parameter)

(binding_pattern
  name: (identifier) @variable)

(var_statement
  name: (identifier) @variable)

(catch_clause
  binding: (identifier) @variable)

(label) @label

; --------------------------------------------------------------------- types

(path_type
  (identifier) @type)

((identifier) @type.builtin
  (#match? @type.builtin "^(Bool|Bytes|Char|Float|Int|Json|List|Map|Never|Option|Range|Result|Self|Text|Unit)$"))

((identifier) @variable.builtin
  (#eq? @variable.builtin "self"))

; ------------------------------------------------------------------- modules

(package_declaration
  path: (package_path (identifier) @module))

(use_declaration
  path: (use_path (identifier) @module))

(use_item
  name: (identifier) @module)

; ------------------------------------------------------------------ operators

[
  "+"
  "-"
  "*"
  "/"
  "%"
  "=="
  "!="
  "<"
  "<="
  ">"
  ">="
  "&&"
  "||"
  "!"
  "&"
  "|"
  "^"
  "<<"
  ">>"
  "??"
  "|>"
  ".."
  "..="
  "..<"
  "="
  "+="
  "-="
  "*="
  "/="
  "%="
  "&="
  "|="
  "^="
  "<<="
  ">>="
  "->"
  "=>"
  "?"
] @operator

["as" "in"] @keyword.operator

; ----------------------------------------------------------------- punctuation

["(" ")" "[" "]" "{" "}"] @punctuation.bracket

["," ";" ":" "."] @punctuation.delimiter

"@" @punctuation.special
