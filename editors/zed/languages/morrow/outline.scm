(function_declaration
  name: (identifier) @name) @item

(function_signature
  name: (identifier) @name) @item

(type_declaration
  name: (identifier) @name) @item

(enum_declaration
  name: (identifier) @name) @item

(trait_declaration
  name: (identifier) @name) @item

(extend_declaration
  target: (type (path_type (identifier) @name))) @item

(const_declaration
  name: (identifier) @name) @item

(static_declaration
  name: (identifier) @name) @item

(enum_variant
  name: (identifier) @name) @item

(record_field
  name: (field_name) @name) @item

(use_declaration
  path: (use_path (identifier) @name)) @item
