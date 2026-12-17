(function_declaration
  name: (identifier) @name) @item

(function_signature
  name: (identifier) @name) @item

(type_declaration
  name: (identifier) @name) @item

(alias_declaration
  name: (identifier) @name) @item

(class_declaration
  name: (identifier) @name) @item

(extern_c_type_declaration
  name: (identifier) @name) @item

(constructor_declaration) @item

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

(package_declaration
  path: (package_path (identifier) @name)) @item

(use_declaration
  path: (use_path (identifier) @name)) @item
