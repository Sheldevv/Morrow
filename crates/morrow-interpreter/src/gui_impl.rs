//! Backend-neutral headless GUI model for `std.gui`.
//!
//! The model is a retained tree of plain `JsonValue` nodes. It has three
//! layers that a future window backend can reuse unchanged:
//!
//! 1. **Widget tree** — `label`, `button`, `text_field`, `checkbox`, `column`,
//!    `row`, `stack`, `spacer` and `divider` constructors plus immutable style
//!    updates (`padding`, `spacing`, `width`, `height`, `grow`, `background`).
//!    A node is an object with `kind` and kind-specific fields. Styles live in
//!    an optional `style` object on the node.
//! 2. **Layout** — `layout(root, width, height)` computes a layout tree. Every
//!    layout node has `kind`, an optional `id`, `rect` (`x`, `y`, `w`, `h`),
//!    `node` (the drawable properties: kind, id, text/value/checked, background)
//!    and `children`. Containers flow along their main axis; `grow` factors
//!    share the remaining main-axis space after fixed sizes and spacing. A
//!    `stack` overlays its children, with the last child on top.
//! 3. **Interaction and rendering** — `hit_test` finds the deepest layout node
//!    containing a point, `dispatch` turns pointer events into widget actions
//!    without mutating the layout tree, and `render_text`/`render_svg` draw the
//!    layout with a light or dark palette from `theme`.
//!
//! No operating-system window or event loop is bound here. The layout and
//! event shapes are the contract a native or browser backend consumes.

use crate::JsonValue;

const MAX_DEPTH: usize = 64;
const TEXT_CANVAS_MAX_WIDTH: i64 = 100;
const TEXT_CANVAS_MAX_HEIGHT: i64 = 40;

const KINDS: [&str; 9] = [
    "label",
    "button",
    "text_field",
    "checkbox",
    "column",
    "row",
    "stack",
    "spacer",
    "divider",
];

fn text(value: &str) -> JsonValue {
    JsonValue::Text(value.to_string())
}

fn number(value: i64) -> JsonValue {
    JsonValue::Number(value.to_string())
}

fn object(fields: Vec<(&str, JsonValue)>) -> JsonValue {
    JsonValue::Object(
        fields
            .into_iter()
            .map(|(key, value)| (key.to_string(), value))
            .collect(),
    )
}

fn get_field<'a>(value: &'a JsonValue, key: &str) -> Option<&'a JsonValue> {
    match value {
        JsonValue::Object(fields) => fields
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value),
        _ => None,
    }
}

fn set_field(value: &mut JsonValue, key: &str, new_value: JsonValue) {
    if let JsonValue::Object(fields) = value {
        if let Some(entry) = fields.iter_mut().find(|(name, _)| name == key) {
            entry.1 = new_value;
        } else {
            fields.push((key.to_string(), new_value));
        }
    }
}

fn as_i64(value: &JsonValue) -> Option<i64> {
    match value {
        JsonValue::Number(text) => text.parse::<i64>().ok(),
        _ => None,
    }
}

fn as_text(value: &JsonValue) -> Option<&str> {
    match value {
        JsonValue::Text(text) => Some(text),
        _ => None,
    }
}

fn as_children(value: &JsonValue) -> Option<&[JsonValue]> {
    match value {
        JsonValue::Array(items) => Some(items),
        _ => None,
    }
}

fn node_kind(node: &JsonValue) -> Result<&str, String> {
    let JsonValue::Object(_) = node else {
        return Err("GUI node must be an object".into());
    };
    let Some(kind) = get_field(node, "kind").and_then(as_text) else {
        return Err("GUI node is missing a text `kind`".into());
    };
    if !KINDS.contains(&kind) {
        return Err(format!("unknown GUI node kind `{kind}`"));
    }
    Ok(kind)
}

fn children_of(node: &JsonValue) -> Result<&[JsonValue], String> {
    match get_field(node, "children") {
        None => Ok(&[]),
        Some(value) => {
            as_children(value).ok_or_else(|| "GUI node `children` must be an array".to_string())
        }
    }
}

fn text_property(node: &JsonValue, key: &str) -> String {
    get_field(node, key)
        .and_then(as_text)
        .unwrap_or("")
        .to_string()
}

fn character_count(value: &str) -> i64 {
    value.chars().count() as i64
}

// ---------------------------------------------------------------------------
// Widget tree constructors and styles
// ---------------------------------------------------------------------------

/// A static text label.
pub fn label(value: &str) -> JsonValue {
    object(vec![("kind", text("label")), ("text", text(value))])
}

/// A clickable button with a stable identifier and label.
pub fn button(id: &str, value: &str) -> JsonValue {
    object(vec![
        ("kind", text("button")),
        ("id", text(id)),
        ("text", text(value)),
    ])
}

/// An editable single-line text field.
pub fn text_field(id: &str, value: &str) -> JsonValue {
    object(vec![
        ("kind", text("text_field")),
        ("id", text(id)),
        ("value", text(value)),
    ])
}

/// A check box. The stored state is not changed by a click; the click emits
/// an action carrying the proposed toggled value.
pub fn checkbox(id: &str, checked: bool) -> JsonValue {
    object(vec![
        ("kind", text("checkbox")),
        ("id", text(id)),
        ("checked", JsonValue::Bool(checked)),
    ])
}

/// A vertical container.
pub fn column(children: Vec<JsonValue>) -> JsonValue {
    object(vec![
        ("kind", text("column")),
        ("children", JsonValue::Array(children)),
    ])
}

/// A horizontal container.
pub fn row(children: Vec<JsonValue>) -> JsonValue {
    object(vec![
        ("kind", text("row")),
        ("children", JsonValue::Array(children)),
    ])
}

/// An overlay container. The last child is drawn on top and wins hit tests.
pub fn stack(children: Vec<JsonValue>) -> JsonValue {
    object(vec![
        ("kind", text("stack")),
        ("children", JsonValue::Array(children)),
    ])
}

/// An empty flexible widget. It grows to fill remaining space when its `grow`
/// factor is unset; an explicit `grow(node, 0)` keeps it at zero size.
pub fn spacer() -> JsonValue {
    object(vec![("kind", text("spacer"))])
}

/// A one-unit horizontal rule.
pub fn divider() -> JsonValue {
    object(vec![("kind", text("divider"))])
}

fn update_style(node: JsonValue, key: &str, value: JsonValue) -> JsonValue {
    let mut node = node;
    if !matches!(node, JsonValue::Object(_)) {
        return node;
    }
    let mut style = match get_field(&node, "style").cloned() {
        Some(JsonValue::Object(fields)) => JsonValue::Object(fields),
        _ => JsonValue::Object(Vec::new()),
    };
    set_field(&mut style, key, value);
    set_field(&mut node, "style", style);
    node
}

/// Set the inner padding of a container node.
pub fn padding(node: JsonValue, amount: i64) -> JsonValue {
    update_style(node, "padding", number(amount))
}

/// Set the gap between children of a `column` or `row`.
pub fn spacing(node: JsonValue, amount: i64) -> JsonValue {
    update_style(node, "spacing", number(amount))
}

/// Set a fixed width for a node.
pub fn width(node: JsonValue, width: i64) -> JsonValue {
    update_style(node, "width", number(width))
}

/// Set a fixed height for a node.
pub fn height(node: JsonValue, height: i64) -> JsonValue {
    update_style(node, "height", number(height))
}

/// Set the main-axis grow factor of a node inside a `column` or `row`.
pub fn grow(node: JsonValue, factor: i64) -> JsonValue {
    update_style(node, "grow", number(factor))
}

/// Set a background colour (any SVG/CSS colour string) for a node.
pub fn background(node: JsonValue, color: &str) -> JsonValue {
    update_style(node, "background", text(color))
}

// ---------------------------------------------------------------------------
// Layout
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rect {
    x: i64,
    y: i64,
    w: i64,
    h: i64,
}

fn rect_json(rect: Rect) -> JsonValue {
    object(vec![
        ("x", number(rect.x)),
        ("y", number(rect.y)),
        ("w", number(rect.w)),
        ("h", number(rect.h)),
    ])
}

fn rect_from_json(node: &JsonValue) -> Option<Rect> {
    let rect = get_field(node, "rect")?;
    Some(Rect {
        x: as_i64(get_field(rect, "x")?)?,
        y: as_i64(get_field(rect, "y")?)?,
        w: as_i64(get_field(rect, "w")?)?,
        h: as_i64(get_field(rect, "h")?)?,
    })
}

#[derive(Clone, Debug, Default)]
struct Style {
    padding: i64,
    spacing: i64,
    width: Option<i64>,
    height: Option<i64>,
    grow: Option<i64>,
    background: Option<String>,
}

fn read_style(node: &JsonValue) -> Result<Style, String> {
    let mut style = Style::default();
    let Some(style_value) = get_field(node, "style") else {
        return Ok(style);
    };
    let JsonValue::Object(fields) = style_value else {
        return Err("GUI node `style` must be an object".into());
    };
    for (key, value) in fields {
        match key.as_str() {
            "padding" | "spacing" | "width" | "height" | "grow" => {
                let Some(amount) = as_i64(value) else {
                    return Err(format!("style `{key}` must be an integer"));
                };
                if amount < 0 {
                    return Err(format!("style `{key}` must be non-negative"));
                }
                match key.as_str() {
                    "padding" => style.padding = amount,
                    "spacing" => style.spacing = amount,
                    "width" => style.width = Some(amount),
                    "height" => style.height = Some(amount),
                    "grow" => style.grow = Some(amount),
                    _ => {}
                }
            }
            "background" => {
                let Some(color) = as_text(value) else {
                    return Err("style `background` must be a text colour".into());
                };
                style.background = Some(color.to_string());
            }
            _ => {}
        }
    }
    Ok(style)
}

fn validate_node(node: &JsonValue, depth: usize) -> Result<(), String> {
    if depth > MAX_DEPTH {
        return Err(format!(
            "GUI layout nesting is too deep (limit {MAX_DEPTH})"
        ));
    }
    let kind = node_kind(node)?;
    for key in ["id", "text", "value"] {
        if let Some(value) = get_field(node, key) {
            if as_text(value).is_none() {
                return Err(format!("GUI node `{key}` must be text"));
            }
        }
    }
    if let Some(checked) = get_field(node, "checked") {
        if !matches!(checked, JsonValue::Bool(_)) {
            return Err("GUI node `checked` must be a boolean".into());
        }
    }
    read_style(node)?;
    let children = children_of(node)?;
    let is_container = matches!(kind, "column" | "row" | "stack");
    if !is_container && !children.is_empty() {
        return Err(format!("`{kind}` nodes cannot have children"));
    }
    for child in children {
        validate_node(child, depth + 1)?;
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Size {
    w: i64,
    h: i64,
}

impl Size {
    fn zero() -> Size {
        Size { w: 0, h: 0 }
    }
}

fn intrinsic_size(node: &JsonValue, depth: usize) -> Result<Size, String> {
    if depth > MAX_DEPTH {
        return Err(format!(
            "GUI layout nesting is too deep (limit {MAX_DEPTH})"
        ));
    }
    let style = read_style(node)?;
    let kind = node_kind(node)?;
    let base = match kind {
        "label" => Size {
            w: character_count(&text_property(node, "text")).max(1),
            h: 1,
        },
        "button" => Size {
            w: character_count(&text_property(node, "text")).saturating_add(4),
            h: 3,
        },
        "text_field" => Size {
            w: character_count(&text_property(node, "value"))
                .saturating_add(2)
                .max(8),
            h: 1,
        },
        "checkbox" => Size { w: 3, h: 1 },
        "spacer" => Size::zero(),
        "divider" => Size { w: 0, h: 1 },
        "column" | "row" => {
            let children = children_of(node)?;
            let mut width = 0i64;
            let mut height = 0i64;
            let mut sum_main = 0i64;
            for child in children {
                let child_style = read_style(child)?;
                let child_base = if matches!(kind, "column") {
                    if child_style.grow.unwrap_or(0) > 0 {
                        0
                    } else {
                        let natural = intrinsic_size(child, depth + 1)?;
                        child_style.height.unwrap_or(natural.h)
                    }
                } else if child_style.grow.unwrap_or(0) > 0 {
                    0
                } else {
                    let natural = intrinsic_size(child, depth + 1)?;
                    child_style.width.unwrap_or(natural.w)
                };
                let natural = intrinsic_size(child, depth + 1)?;
                width = width.max(child_style.width.unwrap_or(natural.w));
                height = height.max(child_style.height.unwrap_or(natural.h));
                sum_main = sum_main.saturating_add(child_base);
            }
            let gaps = if children.is_empty() {
                0
            } else {
                style
                    .spacing
                    .saturating_mul(children.len().saturating_sub(1) as i64)
            };
            let inner_pad = style.padding.saturating_mul(2);
            if matches!(kind, "column") {
                Size {
                    w: width.saturating_add(inner_pad),
                    h: sum_main.saturating_add(gaps).saturating_add(inner_pad),
                }
            } else {
                Size {
                    w: sum_main.saturating_add(gaps).saturating_add(inner_pad),
                    h: height.saturating_add(inner_pad),
                }
            }
        }
        "stack" => {
            let mut width = 0i64;
            let mut height = 0i64;
            for child in children_of(node)? {
                let natural = intrinsic_size(child, depth + 1)?;
                let child_style = read_style(child)?;
                width = width.max(child_style.width.unwrap_or(natural.w));
                height = height.max(child_style.height.unwrap_or(natural.h));
            }
            let pad = style.padding.saturating_mul(2);
            Size {
                w: width.saturating_add(pad),
                h: height.saturating_add(pad),
            }
        }
        _ => Size::zero(),
    };
    Ok(Size {
        w: style.width.unwrap_or(base.w),
        h: style.height.unwrap_or(base.h),
    })
}

fn node_info(node: &JsonValue, kind: &str, style: &Style) -> JsonValue {
    let mut fields = vec![("kind", text(kind))];
    if let Some(id) = get_field(node, "id").and_then(as_text) {
        fields.push(("id", text(id)));
    }
    if let Some(value) = get_field(node, "text").and_then(as_text) {
        fields.push(("text", text(value)));
    }
    if let Some(value) = get_field(node, "value").and_then(as_text) {
        fields.push(("value", text(value)));
    }
    if let Some(checked) = get_field(node, "checked") {
        fields.push(("checked", checked.clone()));
    }
    if let Some(background) = &style.background {
        fields.push(("background", text(background)));
    }
    object(fields)
}

fn layout_node(node: &JsonValue, rect: Rect, depth: usize) -> Result<JsonValue, String> {
    if depth > MAX_DEPTH {
        return Err(format!(
            "GUI layout nesting is too deep (limit {MAX_DEPTH})"
        ));
    }
    let style = read_style(node)?;
    let kind = node_kind(node)?;
    let mut laid_children = Vec::new();
    match kind {
        "column" | "row" => {
            let children = children_of(node)?;
            let inner = Rect {
                x: rect.x.saturating_add(style.padding),
                y: rect.y.saturating_add(style.padding),
                w: (rect.w - style.padding.saturating_mul(2)).max(0),
                h: (rect.h - style.padding.saturating_mul(2)).max(0),
            };
            let vertical = kind == "column";
            let inner_main = if vertical { inner.h } else { inner.w };
            let mut base_main = Vec::with_capacity(children.len());
            let mut grow_factors = Vec::with_capacity(children.len());
            let mut base_sum = 0i64;
            for child in children {
                let child_style = read_style(child)?;
                let child_grow = child_style
                    .grow
                    .unwrap_or(if node_kind(child)? == "spacer" { 1 } else { 0 });
                let child_base = if vertical {
                    match (child_grow > 0, child_style.height) {
                        (true, fixed) => fixed.unwrap_or(0),
                        (false, Some(fixed)) => fixed,
                        (false, None) => intrinsic_size(child, depth + 1)?.h,
                    }
                } else {
                    match (child_grow > 0, child_style.width) {
                        (true, fixed) => fixed.unwrap_or(0),
                        (false, Some(fixed)) => fixed,
                        (false, None) => intrinsic_size(child, depth + 1)?.w,
                    }
                };
                base_main.push(child_base);
                grow_factors.push(child_grow);
                base_sum = base_sum.saturating_add(child_base);
            }
            let gaps = if children.is_empty() {
                0
            } else {
                style
                    .spacing
                    .saturating_mul(children.len().saturating_sub(1) as i64)
            };
            let remaining = (inner_main - gaps - base_sum).max(0);
            let total_grow: i64 = grow_factors.iter().copied().sum();
            let last_grow_index = grow_factors
                .iter()
                .enumerate()
                .filter(|(_, factor)| **factor > 0)
                .map(|(index, _)| index)
                .last();
            let mut distributed = 0i64;
            let mut cursor = if vertical { inner.y } else { inner.x };
            for (index, child) in children.iter().enumerate() {
                let factor = grow_factors[index];
                let mut main_size = base_main[index];
                if factor > 0 && total_grow > 0 {
                    let share = if Some(index) == last_grow_index {
                        remaining - distributed
                    } else {
                        remaining.saturating_mul(factor) / total_grow
                    };
                    distributed += share;
                    main_size = main_size.saturating_add(share);
                }
                let child_style = read_style(child)?;
                let child_rect = if vertical {
                    let child_width = child_style.width.unwrap_or(inner.w).clamp(0, inner.w);
                    Rect {
                        x: inner.x,
                        y: cursor,
                        w: child_width,
                        h: main_size,
                    }
                } else {
                    let child_height = child_style.height.unwrap_or(inner.h).clamp(0, inner.h);
                    Rect {
                        x: cursor,
                        y: inner.y,
                        w: main_size,
                        h: child_height,
                    }
                };
                laid_children.push(layout_node(child, child_rect, depth + 1)?);
                cursor = cursor
                    .saturating_add(main_size)
                    .saturating_add(style.spacing);
            }
        }
        "stack" => {
            let inner = Rect {
                x: rect.x.saturating_add(style.padding),
                y: rect.y.saturating_add(style.padding),
                w: (rect.w - style.padding.saturating_mul(2)).max(0),
                h: (rect.h - style.padding.saturating_mul(2)).max(0),
            };
            for child in children_of(node)? {
                let child_style = read_style(child)?;
                let child_rect = Rect {
                    x: inner.x,
                    y: inner.y,
                    w: child_style.width.unwrap_or(inner.w).clamp(0, inner.w),
                    h: child_style.height.unwrap_or(inner.h).clamp(0, inner.h),
                };
                laid_children.push(layout_node(child, child_rect, depth + 1)?);
            }
        }
        _ => {}
    }
    let mut fields = vec![("kind", text(kind))];
    if let Some(id) = get_field(node, "id").and_then(as_text) {
        fields.push(("id", text(id)));
    }
    fields.push(("rect", rect_json(rect)));
    fields.push(("node", node_info(node, kind, &style)));
    fields.push(("children", JsonValue::Array(laid_children)));
    Ok(object(fields))
}

/// Lay out a widget tree in an `available_width` by `available_height` area.
///
/// The root fills the available area unless its style sets a smaller fixed
/// width or height. Negative sizes and negative style values are errors.
pub fn layout(
    root: &JsonValue,
    available_width: i64,
    available_height: i64,
) -> Result<JsonValue, String> {
    if available_width < 0 || available_height < 0 {
        return Err("available width and height must be non-negative".into());
    }
    validate_node(root, 0)?;
    let style = read_style(root)?;
    let width = style
        .width
        .unwrap_or(available_width)
        .clamp(0, available_width);
    let height = style
        .height
        .unwrap_or(available_height)
        .clamp(0, available_height);
    layout_node(
        root,
        Rect {
            x: 0,
            y: 0,
            w: width,
            h: height,
        },
        0,
    )
}

// ---------------------------------------------------------------------------
// Hit testing and event dispatch
// ---------------------------------------------------------------------------

fn contains(rect: Rect, x: i64, y: i64) -> bool {
    x >= rect.x
        && y >= rect.y
        && x < rect.x.saturating_add(rect.w)
        && y < rect.y.saturating_add(rect.h)
}

fn hit_test_node(node: &JsonValue, x: i64, y: i64) -> Option<JsonValue> {
    let rect = rect_from_json(node)?;
    if !contains(rect, x, y) {
        return None;
    }
    if let Some(children) = get_field(node, "children").and_then(as_children) {
        for child in children.iter().rev() {
            if let Some(hit) = hit_test_node(child, x, y) {
                return Some(hit);
            }
        }
    }
    Some(node.clone())
}

/// Find the deepest layout node whose rectangle contains the point. For a
/// `stack`, later children are on top and are checked first.
pub fn hit_test(layout: &JsonValue, x: i64, y: i64) -> Option<JsonValue> {
    hit_test_node(layout, x, y)
}

fn empty_dispatch() -> JsonValue {
    object(vec![
        ("handled", JsonValue::Bool(false)),
        ("target", JsonValue::Null),
        ("actions", JsonValue::Array(Vec::new())),
    ])
}

/// Dispatch one event against a layout tree.
///
/// Only `{"type": "click", "x": n, "y": n}` is defined. A click on a `button`,
/// `checkbox` or `text_field` marks the event handled and emits one action
/// `{"type": "click", "id": ..., "kind": ...}`. Checkbox actions also carry
/// `"value"` with the proposed toggled boolean; the layout is never mutated.
/// Text-field actions include the current `"value"`. Other events, empty
/// points and non-interactive widgets report `handled: false`.
pub fn dispatch(layout: &JsonValue, event: &JsonValue) -> JsonValue {
    let mut result = empty_dispatch();
    let Some(event_kind) = get_field(event, "type").and_then(as_text) else {
        return result;
    };
    if event_kind != "click" {
        return result;
    }
    let (Some(x), Some(y)) = (
        get_field(event, "x").and_then(as_i64),
        get_field(event, "y").and_then(as_i64),
    ) else {
        return result;
    };
    let Some(hit) = hit_test(layout, x, y) else {
        return result;
    };
    let target = get_field(&hit, "id").cloned().unwrap_or(JsonValue::Null);
    set_field(&mut result, "target", target.clone());
    let Some(kind) = get_field(&hit, "kind").and_then(as_text) else {
        return result;
    };
    if !matches!(kind, "button" | "checkbox" | "text_field") {
        return result;
    }
    let Some(id) = get_field(&hit, "id").and_then(as_text) else {
        return result;
    };
    let mut action_fields = vec![
        ("type", text("click")),
        ("id", text(id)),
        ("kind", text(kind)),
    ];
    let info = get_field(&hit, "node");
    match kind {
        "checkbox" => {
            let checked = info
                .and_then(|node| get_field(node, "checked"))
                .map(|value| matches!(value, JsonValue::Bool(true)))
                .unwrap_or(false);
            action_fields.push(("value", JsonValue::Bool(!checked)));
        }
        "text_field" => {
            let value = info
                .and_then(|node| get_field(node, "value"))
                .cloned()
                .unwrap_or_else(|| text(""));
            action_fields.push(("value", value));
        }
        _ => {}
    }
    set_field(&mut result, "handled", JsonValue::Bool(true));
    set_field(
        &mut result,
        "actions",
        JsonValue::Array(vec![object(action_fields)]),
    );
    result
}

// ---------------------------------------------------------------------------
// Text rendering
// ---------------------------------------------------------------------------

fn widget_label(node: &JsonValue) -> String {
    let kind = get_field(node, "kind").and_then(as_text).unwrap_or("");
    let info = get_field(node, "node");
    let info_text = |key: &str| -> String {
        info.and_then(|value| get_field(value, key))
            .and_then(as_text)
            .unwrap_or("")
            .to_string()
    };
    match kind {
        "label" => info_text("text"),
        "button" => info_text("text"),
        "text_field" => info_text("value"),
        "checkbox" => {
            let checked = info
                .and_then(|value| get_field(value, "checked"))
                .map(|value| matches!(value, JsonValue::Bool(true)))
                .unwrap_or(false);
            if checked {
                "[x]".into()
            } else {
                "[ ]".into()
            }
        }
        _ => String::new(),
    }
}

fn set_cell(canvas: &mut [Vec<char>], x: i64, y: i64, value: char) {
    if x < 0 || y < 0 {
        return;
    }
    let (Ok(x), Ok(y)) = (usize::try_from(x), usize::try_from(y)) else {
        return;
    };
    if let Some(row) = canvas.get_mut(y) {
        if let Some(cell) = row.get_mut(x) {
            *cell = value;
        }
    }
}

fn write_clipped(canvas: &mut [Vec<char>], x: i64, y: i64, max_width: i64, value: &str) {
    if max_width <= 0 {
        return;
    }
    for (index, character) in value.chars().take(max_width as usize).enumerate() {
        set_cell(canvas, x + index as i64, y, character);
    }
}

fn draw_box(canvas: &mut [Vec<char>], rect: Rect) {
    if rect.w < 2 || rect.h < 2 {
        return;
    }
    let right = rect.x + rect.w - 1;
    let bottom = rect.y + rect.h - 1;
    for x in rect.x..=right {
        set_cell(canvas, x, rect.y, '-');
        set_cell(canvas, x, bottom, '-');
    }
    for y in rect.y..=bottom {
        set_cell(canvas, rect.x, y, '|');
        set_cell(canvas, right, y, '|');
    }
    set_cell(canvas, rect.x, rect.y, '+');
    set_cell(canvas, right, rect.y, '+');
    set_cell(canvas, rect.x, bottom, '+');
    set_cell(canvas, right, bottom, '+');
}

fn draw_node(canvas: &mut [Vec<char>], node: &JsonValue) {
    let Some(rect) = rect_from_json(node) else {
        return;
    };
    let Some(kind) = get_field(node, "kind").and_then(as_text) else {
        return;
    };
    if kind == "spacer" {
        return;
    }
    if kind == "divider" {
        let y = rect.y + rect.h / 2;
        for x in rect.x..rect.x.saturating_add(rect.w) {
            set_cell(canvas, x, y, '-');
        }
        return;
    }
    let is_container = matches!(kind, "column" | "row" | "stack");
    if is_container {
        draw_box(canvas, rect);
    } else {
        let label = widget_label(node);
        if rect.w >= 2 && rect.h >= 2 {
            draw_box(canvas, rect);
            if rect.w > 2 && rect.h > 2 {
                write_clipped(canvas, rect.x + 1, rect.y + 1, rect.w - 2, &label);
            }
        } else {
            write_clipped(canvas, rect.x, rect.y, rect.w, &label);
        }
    }
    if let Some(children) = get_field(node, "children").and_then(as_children) {
        for child in children {
            draw_node(canvas, child);
        }
    }
}

/// Draw an ASCII preview of a layout tree. One layout unit is one character.
/// The canvas is bounded to 100 by 40 characters and trailing blanks are
/// trimmed. A zero-size layout renders as an empty string.
pub fn render_text(layout: &JsonValue) -> String {
    let Some(root_rect) = rect_from_json(layout) else {
        return String::new();
    };
    if root_rect.w <= 0 || root_rect.h <= 0 {
        return String::new();
    }
    let width = root_rect.w.min(TEXT_CANVAS_MAX_WIDTH) as usize;
    let height = root_rect.h.min(TEXT_CANVAS_MAX_HEIGHT) as usize;
    let mut canvas = vec![vec![' '; width]; height];
    draw_node(&mut canvas, layout);
    let mut output = String::new();
    for row in canvas {
        let line: String = row.into_iter().collect();
        output.push_str(line.trim_end());
        output.push('\n');
    }
    output
}

// ---------------------------------------------------------------------------
// SVG rendering and themes
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct Palette {
    background: &'static str,
    surface: &'static str,
    text: &'static str,
    accent: &'static str,
    border: &'static str,
}

fn palette(name: &str) -> Palette {
    if name.eq_ignore_ascii_case("dark") {
        Palette {
            background: "#0f172a",
            surface: "#1e293b",
            text: "#e2e8f0",
            accent: "#60a5fa",
            border: "#475569",
        }
    } else {
        Palette {
            background: "#ffffff",
            surface: "#f5f7fa",
            text: "#1f2933",
            accent: "#2563eb",
            border: "#cbd2d9",
        }
    }
}

/// Return the named colour palette (`"light"` or `"dark"`; unknown names use
/// the light palette).
pub fn theme(name: &str) -> JsonValue {
    let normalized = if name.eq_ignore_ascii_case("dark") {
        "dark"
    } else {
        "light"
    };
    let palette = palette(normalized);
    object(vec![
        ("name", text(normalized)),
        ("background", text(palette.background)),
        ("surface", text(palette.surface)),
        ("text", text(palette.text)),
        ("accent", text(palette.accent)),
        ("border", text(palette.border)),
    ])
}

fn escape_xml(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            _ => escaped.push(character),
        }
    }
    escaped
}

fn svg_node(node: &JsonValue, palette: &Palette, is_root: bool, output: &mut String) {
    let Some(rect) = rect_from_json(node) else {
        return;
    };
    let Some(kind) = get_field(node, "kind").and_then(as_text) else {
        return;
    };
    if kind == "spacer" {
        return;
    }
    if kind == "divider" {
        let y = rect.y + rect.h / 2;
        output.push_str(&format!(
            "  <line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"1\"/>\n",
            rect.x,
            y,
            rect.x + rect.w,
            y,
            palette.border
        ));
        return;
    }
    let info = get_field(node, "node");
    let background = info
        .and_then(|value| get_field(value, "background"))
        .and_then(as_text);
    let fill = if kind == "button" {
        palette.accent
    } else if let Some(color) = background {
        color
    } else if is_root {
        palette.background
    } else {
        palette.surface
    };
    output.push_str(&format!(
        "  <rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"4\" fill=\"{}\" stroke=\"{}\"/>\n",
        rect.x, rect.y, rect.w, rect.h, fill, palette.border
    ));
    let label = widget_label(node);
    if !label.is_empty() && rect.w > 6 && rect.h >= 1 {
        let label_fill = if kind == "button" {
            palette.background
        } else {
            palette.text
        };
        let baseline = if rect.h <= 2 {
            rect.y + 12
        } else {
            rect.y + rect.h / 2 + 5
        };
        output.push_str(&format!(
            "  <text x=\"{}\" y=\"{}\" fill=\"{}\" font-family=\"sans-serif\" font-size=\"14\">{}</text>\n",
            rect.x + 6,
            baseline,
            label_fill,
            escape_xml(&label)
        ));
    }
    if let Some(children) = get_field(node, "children").and_then(as_children) {
        for child in children {
            svg_node(child, palette, false, output);
        }
    }
}

/// Render a layout tree as a complete standalone SVG document.
pub fn render_svg(layout: &JsonValue, theme_name: &str) -> String {
    let palette = palette(theme_name);
    let root_rect = rect_from_json(layout).unwrap_or(Rect {
        x: 0,
        y: 0,
        w: 1,
        h: 1,
    });
    let width = root_rect.w.max(1);
    let height = root_rect.h.max(1);
    let mut output = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" viewBox=\"0 0 {width} {height}\">\n"
    );
    output.push_str(&format!(
        "  <rect x=\"0\" y=\"0\" width=\"{width}\" height=\"{height}\" fill=\"{}\"/>\n",
        palette.background
    ));
    svg_node(layout, &palette, true, &mut output);
    output.push_str("</svg>\n");
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect_of(node: &JsonValue) -> Rect {
        rect_from_json(node).expect("layout node has a rect")
    }

    fn id_of(node: &JsonValue) -> Option<&str> {
        get_field(node, "id").and_then(as_text)
    }

    fn kind_of(node: &JsonValue) -> &str {
        get_field(node, "kind").and_then(as_text).unwrap()
    }

    fn child(node: &JsonValue, index: usize) -> &JsonValue {
        &children_of(node).unwrap()[index]
    }

    #[test]
    fn constructors_and_style_updates_are_immutable() {
        let base = label("Hello");
        assert_eq!(kind_of(&base), "label");
        assert_eq!(text_property(&base, "text"), "Hello");
        let padded = padding(
            spacing(
                width(height(grow(background(base.clone(), "#ffeeaa"), 2), 12), 7),
                3,
            ),
            1,
        );
        assert!(get_field(&base, "style").is_none());
        let style = get_field(&padded, "style").unwrap();
        assert_eq!(get_field(style, "padding").and_then(as_i64), Some(1));
        assert_eq!(get_field(style, "spacing").and_then(as_i64), Some(3));
        assert_eq!(get_field(style, "width").and_then(as_i64), Some(7));
        assert_eq!(get_field(style, "height").and_then(as_i64), Some(12));
        assert_eq!(get_field(style, "grow").and_then(as_i64), Some(2));
        assert_eq!(
            get_field(style, "background").and_then(as_text),
            Some("#ffeeaa")
        );

        assert_eq!(kind_of(&button("go", "Go")), "button");
        assert_eq!(kind_of(&text_field("name", "Ada")), "text_field");
        assert_eq!(kind_of(&checkbox("ok", true)), "checkbox");
        assert_eq!(kind_of(&column(Vec::new())), "column");
        assert_eq!(kind_of(&row(Vec::new())), "row");
        assert_eq!(kind_of(&stack(Vec::new())), "stack");
        assert_eq!(kind_of(&spacer()), "spacer");
        assert_eq!(kind_of(&divider()), "divider");
    }

    #[test]
    fn layout_column_applies_padding_spacing_and_intrinsic_sizes() {
        let tree = column(vec![label("Name"), button("save", "Save")]);
        let tree = padding(spacing(tree, 1), 2);
        let frame = layout(&tree, 40, 20).unwrap();
        assert_eq!(
            rect_of(&frame),
            Rect {
                x: 0,
                y: 0,
                w: 40,
                h: 20
            }
        );

        let first = child(&frame, 0);
        assert_eq!(kind_of(first), "label");
        assert_eq!(
            rect_of(first),
            Rect {
                x: 2,
                y: 2,
                w: 36,
                h: 1
            }
        );
        let second = child(&frame, 1);
        assert_eq!(kind_of(second), "button");
        assert_eq!(id_of(second), Some("save"));
        assert_eq!(
            rect_of(second),
            Rect {
                x: 2,
                y: 4,
                w: 36,
                h: 3
            }
        );
        // Node info keeps drawable properties.
        let info = get_field(second, "node").unwrap();
        assert_eq!(get_field(info, "text").and_then(as_text), Some("Save"));
    }

    #[test]
    fn grow_shares_remaining_main_axis_space_and_absorbs_rounding() {
        let tree = column(vec![
            label("fixed"),
            grow(label("one"), 1),
            grow(label("two"), 2),
        ]);
        let frame = layout(&tree, 20, 10).unwrap();
        assert_eq!(rect_of(child(&frame, 0)).h, 1);
        assert_eq!(rect_of(child(&frame, 1)).h, 3);
        assert_eq!(rect_of(child(&frame, 2)).h, 6);

        let even = column(vec![
            grow(label("a"), 1),
            grow(label("b"), 1),
            grow(label("c"), 1),
        ]);
        let frame = layout(&even, 10, 10).unwrap();
        assert_eq!(rect_of(child(&frame, 0)).h, 3);
        assert_eq!(rect_of(child(&frame, 1)).h, 3);
        assert_eq!(rect_of(child(&frame, 2)).h, 4);

        // A spacer has an implicit grow factor of 1.
        let spaced = column(vec![label("top"), spacer(), label("bottom")]);
        let frame = layout(&spaced, 12, 6).unwrap();
        assert_eq!(
            rect_of(child(&frame, 0)),
            Rect {
                x: 0,
                y: 0,
                w: 12,
                h: 1
            }
        );
        assert_eq!(
            rect_of(child(&frame, 1)),
            Rect {
                x: 0,
                y: 1,
                w: 12,
                h: 4
            }
        );
        assert_eq!(
            rect_of(child(&frame, 2)),
            Rect {
                x: 0,
                y: 5,
                w: 12,
                h: 1
            }
        );
    }

    #[test]
    fn row_flow_and_fixed_dimensions_work() {
        let tree = row(vec![label("a"), label("bb"), grow(label("tail"), 1)]);
        let frame = padding(spacing(tree, 1), 0);
        let frame = layout(&frame, 20, 4).unwrap();
        assert_eq!(
            rect_of(child(&frame, 0)),
            Rect {
                x: 0,
                y: 0,
                w: 1,
                h: 4
            }
        );
        assert_eq!(
            rect_of(child(&frame, 1)),
            Rect {
                x: 2,
                y: 0,
                w: 2,
                h: 4
            }
        );
        assert_eq!(
            rect_of(child(&frame, 2)),
            Rect {
                x: 5,
                y: 0,
                w: 15,
                h: 4
            }
        );

        let clamped = column(vec![width(button("wide", "Wide"), 50)]);
        let frame = layout(&clamped, 5, 8).unwrap();
        assert_eq!(
            rect_of(child(&frame, 0)),
            Rect {
                x: 0,
                y: 0,
                w: 5,
                h: 3
            }
        );

        let fixed = column(vec![
            height(button("a", "A"), 2),
            height(button("b", "B"), 1),
        ]);
        let frame = layout(&fixed, 10, 5).unwrap();
        assert_eq!(rect_of(child(&frame, 0)).h, 2);
        assert_eq!(rect_of(child(&frame, 1)).h, 1);
    }

    #[test]
    fn root_fixed_size_is_bounded_by_available_canvas() {
        let tree = width(height(column(vec![label("x")]), 30), 25);
        let frame = layout(&tree, 100, 100).unwrap();
        assert_eq!(
            rect_of(&frame),
            Rect {
                x: 0,
                y: 0,
                w: 25,
                h: 30
            }
        );
        let large = width(column(vec![label("x")]), 500);
        let frame = layout(&large, 40, 20).unwrap();
        assert_eq!(
            rect_of(&frame),
            Rect {
                x: 0,
                y: 0,
                w: 40,
                h: 20
            }
        );
    }

    #[test]
    fn stack_overlays_children_and_hit_test_returns_topmost_deepest_node() {
        let tree = stack(vec![
            button("under", "Under"),
            height(button("over", "Over"), 4),
        ]);
        let frame = layout(&tree, 20, 10).unwrap();
        let hit = hit_test(&frame, 5, 2).unwrap();
        assert_eq!(id_of(&hit), Some("over"));
        assert_eq!(kind_of(&hit), "button");

        let column_tree = column(vec![label("Title"), button("go", "Go")]);
        let frame = layout(&column_tree, 20, 10).unwrap();
        let hit = hit_test(&frame, 3, 2).unwrap();
        assert_eq!(id_of(&hit), Some("go"));
        let hit = hit_test(&frame, 3, 0).unwrap();
        assert_eq!(kind_of(&hit), "label");
        let hit = hit_test(&frame, 3, 9).unwrap();
        assert_eq!(kind_of(&hit), "column");
        assert!(hit_test(&frame, 25, 2).is_none());
        assert!(hit_test(&frame, 3, 12).is_none());
    }

    #[test]
    fn dispatch_emits_widget_actions_without_mutating_layout() {
        let tree = column(vec![
            label("Title"),
            button("go", "Go"),
            checkbox("agree", true),
        ]);
        let frame = layout(&tree, 20, 10).unwrap();

        let click = |x: i64, y: i64| {
            object(vec![
                ("type", text("click")),
                ("x", number(x)),
                ("y", number(y)),
            ])
        };

        let result = dispatch(&frame, &click(5, 2));
        assert_eq!(get_field(&result, "handled"), Some(&JsonValue::Bool(true)));
        assert_eq!(get_field(&result, "target").and_then(as_text), Some("go"));
        let actions = get_field(&result, "actions").and_then(as_children).unwrap();
        assert_eq!(actions.len(), 1);
        assert_eq!(
            get_field(&actions[0], "type").and_then(as_text),
            Some("click")
        );
        assert_eq!(get_field(&actions[0], "id").and_then(as_text), Some("go"));
        assert_eq!(
            get_field(&actions[0], "kind").and_then(as_text),
            Some("button")
        );

        let checkbox_result = dispatch(&frame, &click(1, 4));
        assert_eq!(
            get_field(&checkbox_result, "handled"),
            Some(&JsonValue::Bool(true))
        );
        assert_eq!(
            get_field(&checkbox_result, "target").and_then(as_text),
            Some("agree")
        );
        let actions = get_field(&checkbox_result, "actions")
            .and_then(as_children)
            .unwrap();
        assert_eq!(
            get_field(&actions[0], "kind").and_then(as_text),
            Some("checkbox")
        );
        assert_eq!(
            get_field(&actions[0], "value"),
            Some(&JsonValue::Bool(false)),
            "checkbox click emits the proposed toggled value"
        );
        // The layout still holds the original checked state.
        let info = get_field(child(&frame, 2), "node").unwrap();
        assert_eq!(get_field(info, "checked"), Some(&JsonValue::Bool(true)));

        let label_result = dispatch(&frame, &click(2, 0));
        assert_eq!(
            get_field(&label_result, "handled"),
            Some(&JsonValue::Bool(false))
        );
        assert_eq!(get_field(&label_result, "target"), Some(&JsonValue::Null));
        assert!(get_field(&label_result, "actions")
            .and_then(as_children)
            .unwrap()
            .is_empty());

        let empty_result = dispatch(&frame, &click(19, 9));
        assert_eq!(
            get_field(&empty_result, "handled"),
            Some(&JsonValue::Bool(false))
        );

        let hover = object(vec![("type", text("hover"))]);
        let hover_result = dispatch(&frame, &hover);
        assert_eq!(
            get_field(&hover_result, "handled"),
            Some(&JsonValue::Bool(false))
        );
        assert!(get_field(&hover_result, "actions")
            .and_then(as_children)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn text_field_click_reports_current_value() {
        let tree = column(vec![text_field("name", "Ada")]);
        let frame = layout(&tree, 20, 3).unwrap();
        let event = object(vec![
            ("type", text("click")),
            ("x", number(3)),
            ("y", number(0)),
        ]);
        let result = dispatch(&frame, &event);
        assert_eq!(get_field(&result, "handled"), Some(&JsonValue::Bool(true)));
        let actions = get_field(&result, "actions").and_then(as_children).unwrap();
        assert_eq!(
            get_field(&actions[0], "kind").and_then(as_text),
            Some("text_field")
        );
        assert_eq!(
            get_field(&actions[0], "value").and_then(as_text),
            Some("Ada")
        );
    }

    #[test]
    fn text_rendering_contains_borders_and_widget_labels() {
        let tree = column(vec![
            label("Hello"),
            button("b", "OK"),
            checkbox("c", true),
            checkbox("d", false),
        ]);
        let frame = layout(&tree, 20, 8).unwrap();
        let rendered = render_text(&frame);
        assert!(rendered.contains("Hello"), "{rendered}");
        assert!(rendered.contains("OK"), "{rendered}");
        assert!(rendered.contains("[x]"), "{rendered}");
        assert!(rendered.contains("[ ]"), "{rendered}");
        assert!(rendered.contains('+'), "{rendered}");
        assert!(rendered.contains('-'), "{rendered}");
        assert!(rendered.contains('|'), "{rendered}");
        assert_eq!(rendered.lines().count(), 8);

        let huge = column(vec![label("wide")]);
        let frame = layout(&huge, 500, 500).unwrap();
        let rendered = render_text(&frame);
        assert_eq!(rendered.lines().count(), 40);
        assert!(rendered.lines().all(|line| line.chars().count() <= 100));

        let empty = layout(&column(Vec::new()), 0, 0).unwrap();
        assert_eq!(render_text(&empty), "");
    }

    #[test]
    fn svg_rendering_is_complete_escaping_and_themed() {
        let tree = column(vec![
            label("a & b <c>"),
            button("go", "Go"),
            checkbox("ok", false),
        ]);
        let frame = layout(&tree, 120, 20).unwrap();
        let light = render_svg(&frame, "light");
        assert!(
            light.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""),
            "{light}"
        );
        assert!(light.ends_with("</svg>\n"));
        assert!(light.contains("fill=\"#ffffff\""));
        assert!(light.contains("a &amp; b &lt;c&gt;"));
        assert!(light.contains("#2563eb"));
        assert!(light.contains("[ ]"));

        let dark = render_svg(&frame, "dark");
        assert!(dark.contains("fill=\"#0f172a\""));
        assert!(dark.contains("fill=\"#1e293b\""));
        assert_ne!(light, dark);

        let fallback = render_svg(&frame, "unknown");
        assert!(fallback.contains("fill=\"#ffffff\""));
    }

    #[test]
    fn theme_exposes_documented_palettes() {
        let light = theme("light");
        assert_eq!(get_field(&light, "name").and_then(as_text), Some("light"));
        for key in ["background", "surface", "text", "accent", "border"] {
            assert!(get_field(&light, key).and_then(as_text).is_some(), "{key}");
        }
        let dark = theme("dark");
        assert_eq!(get_field(&dark, "name").and_then(as_text), Some("dark"));
        assert_ne!(
            get_field(&light, "background"),
            get_field(&dark, "background")
        );
        let fallback = theme("solarized");
        assert_eq!(
            get_field(&fallback, "name").and_then(as_text),
            Some("light")
        );
    }

    #[test]
    fn layout_reports_invalid_sizes_styles_kinds_and_nesting() {
        let tree = column(vec![label("x")]);
        assert!(layout(&tree, -1, 10).unwrap_err().contains("non-negative"));
        assert!(layout(&tree, 10, -2).unwrap_err().contains("non-negative"));

        let negative_padding = padding(tree.clone(), -1);
        assert!(layout(&negative_padding, 10, 10)
            .unwrap_err()
            .contains("padding"));

        let negative_grow = grow(tree.clone(), -3);
        assert!(layout(&negative_grow, 10, 10).unwrap_err().contains("grow"));

        let bad_style = object(vec![
            ("kind", text("label")),
            ("text", text("x")),
            ("style", object(vec![("padding", text("lots"))])),
        ]);
        assert!(layout(&bad_style, 10, 10).unwrap_err().contains("integer"));

        let bad_kind = object(vec![("kind", text("canvas"))]);
        assert!(layout(&bad_kind, 10, 10).unwrap_err().contains("unknown"));

        let bad_children = object(vec![
            ("kind", text("label")),
            ("text", text("x")),
            ("children", JsonValue::Array(vec![label("y")])),
        ]);
        assert!(layout(&bad_children, 10, 10)
            .unwrap_err()
            .contains("cannot have children"));

        let mut deep = label("leaf");
        for _ in 0..=MAX_DEPTH {
            deep = column(vec![deep]);
        }
        assert!(layout(&deep, 10, 10).unwrap_err().contains("too deep"));
    }

    #[test]
    fn divider_and_background_are_rendered() {
        let tree = padding(
            column(vec![
                divider(),
                background(label("warm"), "#ffcc00"),
                spacer(),
            ]),
            1,
        );
        let frame = layout(&tree, 12, 4).unwrap();
        let rendered = render_text(&frame);
        assert!(rendered.contains("warm"), "{rendered}");
        assert!(rendered.lines().nth(1).unwrap().contains('-'));
        let svg = render_svg(&frame, "light");
        assert!(svg.contains("stroke=\"#cbd2d9\""));
        assert!(svg.contains("fill=\"#ffcc00\""));
        assert!(svg.contains("<text"));
    }
}
