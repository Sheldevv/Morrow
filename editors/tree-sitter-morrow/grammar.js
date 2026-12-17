/**
 * Tree-sitter grammar for the Morrow language.
 *
 * Syntax authority: spec/01-syntax.md and spec/grammar.ebnf. This grammar
 * covers the brace form that the reference compiler implements, plus the
 * parsed-but-rejected shapes (trait, extern, static) so editors can highlight
 * a file that the compiler will explain.
 *
 * Newlines are not tokens. Statements end where the next statement cannot
 * continue the previous expression, which matches the closed continuation list
 * in the language manual closely enough for highlighting and structural
 * navigation. The parser itself remains the authority for errors.
 */

const PREC = {
  catch: 1,
  pipe: 2,
  coalesce: 3,
  or: 4,
  and: 5,
  compare: 6,
  bitor: 7,
  bitxor: 8,
  bitand: 9,
  shift: 10,
  range: 11,
  add: 12,
  mul: 13,
  cast: 14,
  unary: 15,
  postfix: 16,
};

const commaSep = (rule) => optional(seq(rule, repeat(seq(',', rule)), optional(',')));
const commaSep1 = (rule) => seq(rule, repeat(seq(',', rule)), optional(','));
const newlineSep = (rule) => seq(rule, repeat(seq(optional(','), rule)));

module.exports = grammar({
  name: 'morrow',

  word: ($) => $.identifier,

  externals: ($) => [$.block_comment, $.line_break],

  extras: ($) => [
    /\s/,
    $.comment,
    $.doc_comment,
    $.block_comment,
    $.doc_block_comment,
  ],

  conflicts: ($) => [
    [$.record_type, $.map_type],
    [$.field_name, $.path_type],
    [$.block, $.object_literal],
    [$.block, $.object_body],
    [$._expression, $.struct_literal],
    [$.variant_pattern, $.binding_pattern],
    [$.struct_pattern, $.binding_pattern],
    [$.closure_expression, $._expression],
    [$.primary_expression, $.path_expression],
    [$.field_suffix, $.method_suffix],
    [$.assignment_statement, $.expression_statement],
    [$.primary_expression, $.place_expression],
    [$.primary_expression, $.struct_literal],
    [$.throws_clause],
    [$.extern_block, $.extern_c_type_declaration],
    [$.class_field, $.constructor_declaration],
    [$.class_declaration],
    [$.function_declaration, $.function_signature],
  ],

  rules: {
    source_file: ($) =>
      seq(optional($.shebang), optional($.package_declaration), repeat($._item)),

    shebang: (_) => token(/#![^\n]*/),

    package_declaration: ($) =>
      seq('package', field('path', $.package_path)),

    package_path: ($) => prec.left(seq($.identifier, repeat(seq('.', $.identifier)))),

    // ---------------------------------------------------------------- items

    _item: ($) =>
      choice(
        $.function_declaration,
        $.type_declaration,
        $.alias_declaration,
        $.class_declaration,
        $.extern_c_type_declaration,
        $.const_declaration,
        $.enum_declaration,
        $.extend_declaration,
        $.trait_declaration,
        $.use_declaration,
        $.extern_block,
        $.static_declaration,
        $.region_statement,
      ),

    attribute: ($) =>
      seq(
        '@',
        optional(seq(field('qualifier', $.identifier), ':')),
        field('name', $.identifier),
        optional(seq('(', commaSep($.attribute_argument), ')')),
      ),

    attribute_argument: ($) =>
      seq(
        optional(seq(field('name', $.identifier), ':')),
        field('value', choice($.identifier, $.string, $.number, $.boolean_literal)),
      ),

    visibility: (_) => choice('pub', seq('pub', '(', 'package', ')')),

    where_clause: ($) =>
      seq('where', $.where_bound, repeat(seq(',', $.where_bound))),

    where_bound: ($) =>
      seq(
        optional(seq(field('name', $.identifier), ':')),
        field('bound', choice('pure', $._bounds)),
      ),

    function_declaration: ($) =>
      seq(
        repeat($.attribute),
        optional($.visibility),
        optional('unsafe'),
        optional('comptime'),
        'fn',
        field('name', $.identifier),
        optional($.type_parameters),
        field('parameters', $.parameters),
        optional(seq('->', field('return_type', $.type))),
        optional('pure'),
        optional($.throws_clause),
        optional($.where_clause),
        repeat($.requires_clause),
        repeat($.ensures_clause),
        choice(
          field('body', $.block),
          seq('=', field('body', $._expression)),
        ),
      ),

    function_signature: ($) =>
      seq(
        repeat($.attribute),
        optional('unsafe'),
        optional('comptime'),
        'fn',
        field('name', $.identifier),
        optional($.type_parameters),
        field('parameters', $.parameters),
        optional(seq('->', field('return_type', $.type))),
        optional('pure'),
        optional($.throws_clause),
        optional($.where_clause),
        optional(choice($.block, seq('=', $._expression))),
      ),

    requires_clause: ($) => seq('requires', field('condition', $._expression)),
    ensures_clause: ($) => seq('ensures', field('condition', $._expression)),

    throws_clause: ($) =>
      seq('throws', field('error', $.type), repeat(seq(',', field('error', $.type)))),

    type_parameters: ($) =>
      seq('<', commaSep1(field('parameter', $.type_parameter)), '>'),

    type_parameter: ($) =>
      choice(
        $.label,
        seq(
          field('name', $.identifier),
          optional(seq(':', field('bound', $._bounds))),
          optional(seq('=', field('default', $.type))),
        ),
        seq(
          'const',
          field('name', $.identifier),
          ':',
          field('type', $.type),
          optional(seq('=', field('default', $._expression))),
        ),
      ),

    parameters: ($) =>
      seq('(', commaSep($.parameter), ')'),

    parameter: ($) =>
      seq(
        optional('...'),
        field('name', $.identifier),
        ':',
        field('type', $.type),
        optional(seq('=', field('default', $._expression))),
      ),

    const_declaration: ($) =>
      seq(
        repeat($.attribute),
        optional($.visibility),
        'const',
        field('name', $.identifier),
        optional(seq(':', field('type', $.type))),
        '=',
        field('value', $._expression),
      ),

    static_declaration: ($) =>
      seq(
        repeat($.attribute),
        optional($.visibility),
        'static',
        field('name', $.identifier),
        optional(seq(':', field('type', $.type))),
        '=',
        field('value', $._expression),
      ),

    type_declaration: ($) =>
      seq(
        repeat($.attribute),
        optional($.visibility),
        'type',
        field('name', $.identifier),
        optional($.type_parameters),
        '=',
        choice(
          field('body', $.record_type),
          seq(field('distinct', 'distinct'), field('underlying', $.type)),
          field('underlying', $.type),
        ),
      ),

    alias_declaration: ($) =>
      seq(
        repeat($.attribute),
        optional($.visibility),
        'alias',
        field('name', $.identifier),
        optional($.type_parameters),
        '=',
        field('underlying', $.type),
      ),

    class_declaration: ($) =>
      seq(
        repeat($.attribute),
        optional($.visibility),
        optional('data'),
        'class',
        field('name', $.identifier),
        optional($.type_parameters),
        optional(field('parameters', $.parameters)),
        optional(
          seq(
            '{',
            repeat(
              choice(
                $.constructor_declaration,
                $.init_block,
                $.function_declaration,
                $.function_signature,
                $.class_field,
              ),
            ),
            '}',
          ),
        ),
      ),

    class_field: ($) => $.record_field,

    constructor_declaration: ($) =>
      seq(
        repeat($.attribute),
        optional($.visibility),
        'constructor',
        field('parameters', $.parameters),
        $.block,
      ),

    init_block: ($) =>
      seq(
        repeat($.attribute),
        'init',
        $.block,
      ),

    extern_c_type_declaration: ($) =>
      seq(
        repeat($.attribute),
        optional($.visibility),
        'extern',
        choice('c', $.string),
        'type',
        field('name', $.identifier),
        optional($.type_parameters),
        '=',
        choice(
          field('body', $.record_type),
          field('underlying', $.type),
        ),
      ),

    record_type: ($) =>
      seq('{', optional(seq(newlineSep($.record_field), optional(','))), '}'),

    record_field: ($) =>
      prec(
        1,
        seq(
          repeat($.attribute),
          optional($.visibility),
          field('name', $.field_name),
          ':',
          field('type', $.type),
          optional(seq('=', field('default', $._expression))),
        ),
      ),

    field_name: ($) => alias($.identifier, $.field_name),

    enum_declaration: ($) =>
      seq(
        repeat($.attribute),
        optional($.visibility),
        'enum',
        field('name', $.identifier),
        optional($.type_parameters),
        '{',
        repeat($.enum_variant),
        '}',
      ),

    enum_variant: ($) =>
      seq(
        repeat($.attribute),
        field('name', $.identifier),
        optional(
          choice(
            field('fields', $.positional_variant_fields),
            field('fields', $.named_variant_fields),
          ),
        ),
        optional(','),
      ),

    positional_variant_fields: ($) =>
      seq('(', commaSep($.variant_payload), ')'),

    named_variant_fields: ($) =>
      seq('{', optional(seq(newlineSep($.record_field), optional(','))), '}'),

    variant_payload: ($) =>
      seq(optional(seq(field('name', $.identifier), ':')), field('type', $.type)),

    extend_declaration: ($) =>
      seq(
        repeat($.attribute),
        optional($.visibility),
        'extend',
        field('target', $.type),
        optional(seq(':', commaSep1(field('trait', $.type)))),
        '{',
        repeat(choice($.function_declaration, $.type_declaration, $.const_declaration)),
        '}',
      ),

    trait_declaration: ($) =>
      seq(
        repeat($.attribute),
        optional($.visibility),
        optional('unsafe'),
        'trait',
        field('name', $.identifier),
        optional($.type_parameters),
        optional(seq(':', commaSep1(field('bound', $.type)))),
        '{',
        repeat(choice($.function_signature, $.trait_type_item, $.trait_const_item)),
        '}',
      ),

    trait_type_item: ($) =>
      seq('type', field('name', $.identifier), optional(seq(':', $._bounds))),

    trait_const_item: ($) =>
      seq(
        'const',
        field('name', $.identifier),
        ':',
        field('type', $.type),
        optional(seq('=', field('value', $._expression))),
      ),

    _bounds: ($) => prec.left(seq($.type, repeat(seq('+', $.type)))),

    use_declaration: ($) =>
      seq(
        optional($.visibility),
        choice('use', 'import'),
        field('path', $.use_path),
        optional(seq('as', field('alias', $.identifier))),
      ),

    use_path: ($) =>
      prec.left(
        seq(
          $.identifier,
          repeat(seq('.', $.identifier)),
          optional(
            choice(
              seq('.', '*'),
              seq('.', '{', commaSep($.use_item), '}', optional(seq('.', '*'))),
            ),
          ),
        ),
      ),

    use_item: ($) =>
      seq(
        field('name', $.identifier),
        repeat(seq('.', field('name', $.identifier))),
        optional(seq('.', '*')),
        optional(seq('as', field('alias', $.identifier))),
      ),

    extern_block: ($) =>
      seq(
        'extern',
        optional(choice($.string, seq('c', $.string))),
        '{',
        repeat(choice($.function_signature, $.opaque_type, $.type_declaration_fragment)),
        '}',
      ),

    opaque_type: ($) => seq('type', field('name', $.identifier)),

    type_declaration_fragment: ($) =>
      seq('type', field('name', $.identifier), '=', field('body', $.type)),

    // ------------------------------------------------------------ statements

    block: ($) => prec.dynamic(1, seq('{', repeat($._statement), '}')),

    _statement: ($) =>
      choice(
        $._item,
        $.let_statement,
        $.var_statement,
        $.assignment_statement,
        $.defer_statement,
        $.labeled_statement,
        $.expression_statement,
      ),

    let_statement: ($) =>
      seq(
        'let',
        field('pattern', $.pattern),
        optional(seq(':', field('type', $.type))),
        '=',
        field('value', $._expression),
      ),

    var_statement: ($) =>
      seq(
        'var',
        field('name', $.identifier),
        optional(seq(':', field('type', $.type))),
        optional(seq('=', field('value', $._expression))),
      ),

    assignment_statement: ($) =>
      seq(
        field('left', $.place_expression),
        field(
          'operator',
          choice(
            '=',
            '+=',
            '-=',
            '*=',
            '/=',
            '%=',
            '&=',
            '|=',
            '^=',
            '<<=',
            '>>=',
          ),
        ),
        field('right', $._expression),
      ),

    place_expression: ($) => choice($.identifier, $.postfix_expression),

    defer_statement: ($) => seq('defer', field('body', $.block)),

    region_statement: ($) =>
      seq('region', field('name', $.identifier), field('body', $.block)),

    labeled_statement: ($) =>
      seq(
        field('label', $.label),
        ':',
        choice($.for_expression, $.while_expression, $.loop_expression),
      ),

    expression_statement: ($) => $._expression,

    label: (_) => token(/'[\p{L}_][\p{L}\p{Nd}_]*/u),

    // ----------------------------------------------------------- expressions

    _expression: ($) => choice($.catch_expression, $.pipeline_expression),

    catch_expression: ($) =>
      prec.left(
        PREC.catch,
        seq(
          field('value', $.pipeline_expression),
          repeat1($.catch_clause),
        ),
      ),

    catch_clause: ($) =>
      seq(
        'catch',
        optional(
          seq(
            '(',
            optional(
              seq(
                field('binding', $.identifier),
                optional(seq(':', field('type', $.type))),
              ),
            ),
            ')',
          ),
        ),
        field('body', $.block),
      ),

    pipeline_expression: ($) =>
      prec.left(
        PREC.pipe,
        seq(
          field('value', $.coalesce_expression),
          repeat(seq('|>', field('target', $.pipe_target))),
        ),
      ),

    pipe_target: ($) =>
      prec.right(
      choice(
        seq('.', field('name', $.identifier), optional(field('arguments', $.arguments))),
        seq(
          field('name', $.identifier),
          optional(field('type_arguments', $.type_arguments)),
          optional(field('arguments', $.arguments)),
        ),
      )),

    coalesce_expression: ($) =>
      prec.right(
        PREC.coalesce,
        seq(
          field('left', $.or_expression),
          optional(seq('??', field('right', $.coalesce_expression))),
        ),
      ),

    or_expression: ($) =>
      prec.left(PREC.or, seq($.and_expression, repeat(seq('||', $.and_expression)))),

    and_expression: ($) =>
      prec.left(
        PREC.and,
        seq($.compare_expression, repeat(seq('&&', $.compare_expression))),
      ),

    compare_expression: ($) =>
      prec.left(
        PREC.compare,
        seq(
          $.bitor_expression,
          optional(seq(choice('==', '!=', '<', '<=', '>', '>='), $.bitor_expression)),
        ),
      ),

    bitor_expression: ($) =>
      prec.left(PREC.bitor, seq($.bitxor_expression, repeat(seq('|', $.bitxor_expression)))),

    bitxor_expression: ($) =>
      prec.left(PREC.bitxor, seq($.bitand_expression, repeat(seq('^', $.bitand_expression)))),

    bitand_expression: ($) =>
      prec.left(PREC.bitand, seq($.shift_expression, repeat(seq('&', $.shift_expression)))),

    shift_expression: ($) =>
      prec.left(
        PREC.shift,
        seq($.range_expression, repeat(seq(choice('<<', '>>'), $.range_expression))),
      ),

    range_expression: ($) =>
      prec.left(
        PREC.range,
        seq(
          $.additive_expression,
          optional(
            choice(
              seq(choice('..', '..=', '..<'), $.additive_expression),
              seq('..', optional($.additive_expression)),
            ),
          ),
        ),
      ),

    additive_expression: ($) =>
      prec.left(
        PREC.add,
        seq($.multiplicative_expression, repeat(seq(choice('+', '-'), $.multiplicative_expression))),
      ),

    multiplicative_expression: ($) =>
      prec.left(
        PREC.mul,
        seq($.cast_expression, repeat(seq(choice('*', '/', '%'), $.cast_expression))),
      ),

    cast_expression: ($) =>
      prec.left(PREC.cast, seq($.unary_expression, repeat(seq('as', $.type)))),

    unary_expression: ($) =>
      choice(
        prec(PREC.unary, seq(choice('-', '!', '~', '*'), $.unary_expression)),
        $.postfix_expression,
      ),

    postfix_expression: ($) =>
      prec.right(seq($.primary_expression, repeat($._postfix_suffix))),

    _postfix_suffix: ($) =>
      choice(
        $.call_suffix,
        $.method_suffix,
        $.field_suffix,
        $.index_suffix,
        $.try_suffix,
      ),

    call_suffix: ($) => field('arguments', $.arguments),

    method_suffix: ($) =>
      prec(
        2,
        seq(
          '.',
          field('method', $.identifier),
          field('arguments', $.arguments),
        ),
      ),

    field_suffix: ($) =>
      prec.dynamic(-1, prec(1, seq('.', field('field', $.identifier)))),

    index_suffix: ($) =>
      seq('[', field('index', $._expression), ']'),

    try_suffix: (_) => '?',

    primary_expression: ($) =>
      choice(
        $.literal,
        $.identifier,
        $.parenthesized_expression,
        $.unit_expression,
        $.list_literal,
        $.object_literal,
        $.map_literal,
        $.variant_expression,
        $.struct_literal,
        $.generic_call_expression,
        $.if_expression,
        $.match_expression,
        $.loop_expression,
        $.for_expression,
        $.while_expression,
        $.closure_expression,
        $.return_expression,
        $.throw_expression,
        $.break_expression,
        $.continue_expression,
        $.scope_expression,
        $.unsafe_expression,
        $.panic_expression,
      ),

    parenthesized_expression: ($) =>
      seq('(', field('value', $._expression), optional(','), ')'),

    unit_expression: (_) => seq('(', ')'),

    path_expression: ($) =>
      prec.left(seq($.identifier, repeat1(seq('.', $.identifier)))),

    literal: ($) =>
      choice(
        $.number,
        $.string,
        $.multiline_string,
        $.raw_string,
        $.byte_string,
        $.char_literal,
        $.boolean_literal,
        $.null_literal,
      ),

    boolean_literal: (_) => choice('true', 'false'),

    null_literal: (_) => choice('null', 'None', 'Unit'),

    number: (_) =>
      token(
        choice(
          /0[xX][0-9a-fA-F_]+(?:i8|i16|i32|i64|i128|u8|u16|u32|u64|u128|isize|usize|f32|f64)?/,
          /0[oO][0-7_]+(?:i8|i16|i32|i64|i128|u8|u16|u32|u64|u128|isize|usize|f32|f64)?/,
          /0[bB][01_]+(?:i8|i16|i32|i64|i128|u8|u16|u32|u64|u128|isize|usize|f32|f64)?/,
          /\d[\d_]*\.\d[\d_]*(?:[eE][+-]?\d[\d_]*)?(?:f32|f64)?/,
          /\d[\d_]*[eE][+-]?\d[\d_]*(?:f32|f64)?/,
          /\d[\d_]*(?:i8|i16|i32|i64|i128|u8|u16|u32|u64|u128|isize|usize|f32|f64)?/,
        ),
      ),

    string: ($) => seq('"', repeat(choice($.escape_sequence, $.interpolation, /[^"\\{]+/)), '"'),

    multiline_string: ($) =>
      seq(
        '"""',
        repeat(choice($.escape_sequence, $.interpolation, /[^"\\{]+/)),
        '"""',
      ),

    raw_string: (_) => token(/r"[^"\n]*"/),

    byte_string: (_) => token(/b"(?:\\u\{[0-9a-fA-F]+\}|\\x[0-9a-fA-F]{2}|\\.|[^"\\])*"/),

    char_literal: (_) => token(/'(?:\\u\{[0-9a-fA-F]+\}|\\.|[^'\\\n])'/),

    escape_sequence: (_) =>
      token(/\\(?:u\{[0-9a-fA-F]+\}|x[0-9a-fA-F]{2}|[\\{}"'ntr0])/),

    interpolation: ($) =>
      seq(
        '{',
        optional(
          choice(
            prec.dynamic(
              1,
              seq(
                field('value', $._expression),
                optional(seq(':', field('format', $.format_specification))),
              ),
            ),
            $.escaped_interpolation_text,
            $.interpolation_text,
          ),
        ),
        '}',
      ),

    escaped_interpolation_text: (_) => token(/[^{}]*\\[^{}]*/),
    interpolation_text: (_) => token(prec(-1, /[^{}]+/)),

    format_specification: (_) => token(/[^}\n]+/),

    list_literal: ($) =>
      seq('[', commaSep($._expression), ']'),

    object_literal: ($) => $.object_body,

    object_body: ($) =>
      seq('{', newlineSep($.field_initializer), optional(','), '}'),

        // A bare name without `:` is field shorthand: `{ name }` is
    // `{ name: name }` (spec 01 §1.5).
    field_initializer: ($) =>
      choice(
        seq(
          field('name', choice($.identifier, $.string)),
          ':',
          field('value', $._expression),
        ),
        prec(1, seq(field('name', $.identifier))),
      ),

    map_literal: ($) =>
      seq(
        'map',
        '{',
        optional(seq(newlineSep($.map_entry), optional(','))),
        '}',
      ),

    map_entry: ($) =>
      seq(
        field('key', choice($.string, $.number, $.char_literal, seq('-', $.number))),
        ':',
        field('value', $._expression),
      ),

    variant_expression: ($) =>
      prec.right(
        seq(
          '.',
          field('variant', $.identifier),
          optional(field('arguments', $.arguments)),
        ),
      ),

    variant_access: ($) =>
      prec(
        2,
        seq(
          field('type', $.type_name),
          '.',
          field('variant', $.variant_name),
        ),
      ),

    type_name: (_) => /[\p{Lu}][_\p{L}\p{Nd}]*/u,
    variant_name: (_) => /[\p{Lu}][_\p{L}\p{Nd}]*/u,

    generic_call_expression: ($) =>
      prec(
        1,
        seq(
          field('function', $.path_expression),
          field('type_arguments', $.type_arguments),
          field('arguments', $.arguments),
        ),
      ),

    struct_literal: ($) =>
      prec.dynamic(
        0,
        seq(field('type', choice($.identifier, $.path_expression)), field('fields', $.object_body)),
      ),

    arguments: ($) =>
      seq('(', commaSep($.argument), ')'),

    argument: ($) =>
      choice(
        seq(field('name', $.identifier), ':', field('value', $._expression)),
        field('value', $._expression),
      ),

    if_expression: ($) =>
      prec.right(
      seq(
        'if',
        choice(
          seq('let', field('pattern', $.pattern), '=', field('value', $._expression)),
          field('condition', $._expression),
        ),
        field('then', $.block),
        optional(
          seq('else', field('else', choice($.block, $.if_expression))),
        ),
      )),

    match_expression: ($) =>
      seq(
        'match',
        field('value', $._expression),
        '{',
        repeat(seq(optional($.line_break), $.match_arm)),
        optional($.line_break),
        '}',
      ),

    match_arm: ($) =>
      seq(
        field('pattern', $.pattern),
        optional(seq('if', field('guard', $._expression))),
        '=>',
        field('body', choice($.block, $._expression)),
        optional(','),
      ),

    loop_expression: ($) => seq('loop', field('body', $.block)),

    for_expression: ($) =>
      seq(
        'for',
        optional('mut'),
        field('pattern', $.pattern),
        'in',
        field('value', $._expression),
        field('body', $.block),
      ),

    while_expression: ($) =>
      seq('while', field('condition', $._expression), field('body', $.block)),

    closure_expression: ($) =>
      choice(
        seq(
          optional('move'),
          '||',
          optional(seq('->', field('return_type', $.type))),
          field('body', choice($.block, $._expression)),
        ),
        seq(
          optional('move'),
          '|',
          optional(commaSep($.closure_parameter)),
          '|',
          optional(seq('->', field('return_type', $.type))),
          field('body', choice($.block, $._expression)),
        ),
      ),

    closure_parameter: ($) =>
      seq(
        field('name', $.identifier),
        optional(seq(':', field('type', $.type))),
      ),

    return_expression: ($) =>
      prec.right(seq('return', optional(field('value', $._expression)))),
    throw_expression: ($) => seq('throw', field('value', $._expression)),
    break_expression: ($) =>
      prec.right(
        seq('break', optional(field('label', $.label)), optional(field('value', $._expression))),
      ),
    continue_expression: ($) =>
      prec.right(seq('continue', optional(field('label', $.label)))),
    scope_expression: ($) =>
      seq('scope', optional(field('name', $.identifier)), field('body', $.block)),
    unsafe_expression: ($) => seq('unsafe', field('body', $.block)),
    panic_expression: ($) => seq('panic', field('arguments', $.arguments)),

    // -------------------------------------------------------------- patterns

    pattern: ($) =>
      choice(
        $.wildcard_pattern,
        $.literal_pattern,
        $.range_pattern,
        $.tuple_pattern,
        $.list_pattern,
        $.variant_pattern,
        $.struct_pattern,
        $.newtype_pattern,
        $.binding_pattern,
      ),

    wildcard_pattern: (_) => token('_'),

    literal_pattern: ($) =>
      choice(
        $.number,
        $.string,
        $.char_literal,
        $.boolean_literal,
        $.null_literal,
      ),

    range_pattern: ($) =>
      prec(
        1,
        seq(
          field('start', choice($.number, $.char_literal)),
          choice('..', '..<', '..='),
          field('end', choice($.number, $.char_literal)),
        ),
      ),

    binding_pattern: ($) =>
      seq(field('name', $.identifier), optional(seq('@', field('subpattern', $.pattern)))),

    tuple_pattern: ($) => seq('(', commaSep($.pattern), ')'),

    list_pattern: ($) =>
      seq(
        '[',
        optional(
          seq(
            commaSep1($.pattern),
            optional(seq(',', '..', optional(field('rest', $.identifier)))),
          ),
        ),
        ']',
      ),

    variant_pattern: ($) =>
      prec(
        2,
        seq(
          choice(
            seq('.', field('variant', $.identifier)),
            seq(field('type', choice($.identifier, $.path_expression)), '.', field('variant', $.identifier)),
          ),
          optional(choice(field('fields', $.tuple_pattern), field('fields', $.record_pattern))),
        ),
      ),

    struct_pattern: ($) =>
      prec(1, seq(field('type', $.identifier), field('fields', $.record_pattern))),

    newtype_pattern: ($) =>
      prec(1, seq(field('type', $.identifier), field('fields', $.tuple_pattern))),

    record_pattern: ($) =>
      seq('{', optional(seq(newlineSep($.field_pattern), optional(','))), '}'),

    field_pattern: ($) =>
      choice(
        seq(field('name', $.identifier), optional(seq(':', field('value', $.pattern)))),
        '..',
      ),

    // ----------------------------------------------------------------- types

    type: ($) => prec.right(seq($._type_atom, repeat($._type_suffix))),

    _type_atom: ($) =>
      choice(
        $.view_type,
        $.mut_type,
        $.dyn_type,
        $.function_type,
        $.tuple_type,
        $.slice_type,
        $.array_type,
        $.map_type,
        $.path_type,
      ),

    view_type: ($) => seq('view', field('inner', $.type)),
    mut_type: ($) => seq('mut', field('inner', $.type)),
    dyn_type: ($) => seq('dyn', field('bounds', $._bounds)),

    _type_suffix: ($) => choice('?', seq('[', optional($.number), ']')),

    function_type: ($) =>
      prec.right(
      seq(
        'fn',
        '(',
        commaSep($.type),
        ')',
        optional(seq('->', $.type)),
        optional($.throws_clause),
        optional('pure'),
      )),

    tuple_type: ($) => seq('(', commaSep1($.type), ')'),

    slice_type: ($) => seq('[', $.type, ']'),

    array_type: ($) => seq('[', $.type, ';', $.number, ']'),

    map_type: ($) => seq('{', field('key', $.type), ':', field('value', $.type), '}'),

    path_type: ($) =>
      prec.left(
        seq(
          $.identifier,
          repeat(seq('.', $.identifier)),
          optional($.type_arguments),
        ),
      ),

    type_arguments: ($) => seq('<', commaSep1($.type_argument), '>'),

    type_argument: ($) => choice($.type, $.number, $.label),

    // ------------------------------------------------------------- terminals

    identifier: (_) => /[_\p{L}][_\p{L}\p{Nd}]*/u,

    comment: (_) => token(seq('//', /[^\n]*/)),

    doc_comment: (_) =>
      token(prec(1, choice(seq('///', /[^\n]*/), seq('//!', /[^\n]*/)))),

    doc_block_comment: (_) =>
      token(/\/\*\*[^*]*\*+(?:[^/*][^*]*\*+)*\//),
  },
});
