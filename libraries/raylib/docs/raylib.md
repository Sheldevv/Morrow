# @morrow/raylib 0.1.0

Package kind: `native-library`

## Camera2D

```morrow
type Camera2D = { offset: Vector2, target: Vector2, rotation: Float, zoom: Float }
```

A 2D camera matching raylib's `Camera2D` layout.

## Color

```morrow
type Color = { r: Int, g: Int, b: Int, a: Int }
```

An RGBA color matching raylib's `Color` channels (0 to 255 each).

## Key

```morrow
enum Key { Space, Escape, Enter, Backspace, Tab, Left, Right, Up, Down, A, B, C, D }
```

Basic raylib-style key codes. Values match raylib's keyboard constants where listed in `headers/raylib.h`.

## Rectangle

```morrow
type Rectangle = { x: Float, y: Float, width: Float, height: Float }
```

An axis-aligned rectangle matching raylib's `Rectangle` layout.

## Rectangle.contains

```morrow
fn Rectangle.contains(self: view Rectangle, point: Vector2) -> Bool
```

Returns true when a point lies inside or on the edge of the rectangle.

| Parameter | Type | Description |
|---|---|---|
| `point` | `Vector2` | Point to test. |

**Returns:** {Bool} Whether the point is inside.

## Vector2

```morrow
type Vector2 = { x: Float, y: Float }
```

A 2D vector matching raylib's `Vector2` layout.

## Vector2.add

```morrow
fn Vector2.add(self: view Vector2, other: Vector2) -> Vector2
```

Adds another vector.

| Parameter | Type | Description |
|---|---|---|
| `other` | `Vector2` | Vector to add. |

**Returns:** {Vector2} The component-wise sum.

## Vector2.dot

```morrow
fn Vector2.dot(self: view Vector2, other: Vector2) -> Float
```

Returns the dot product with another vector.

| Parameter | Type | Description |
|---|---|---|
| `other` | `Vector2` | Other vector. |

**Returns:** {Float} The dot product.

## Vector2.scale

```morrow
fn Vector2.scale(self: view Vector2, factor: Float) -> Vector2
```

Multiplies both components by a scalar.

| Parameter | Type | Description |
|---|---|---|
| `factor` | `Float` | Scalar factor. |

**Returns:** {Vector2} The scaled vector.

## Vector2.sub

```morrow
fn Vector2.sub(self: view Vector2, other: Vector2) -> Vector2
```

Subtracts another vector.

| Parameter | Type | Description |
|---|---|---|
| `other` | `Vector2` | Vector to subtract. |

**Returns:** {Vector2} The component-wise difference.

## camera2D

```morrow
fn camera2D(offset: Vector2, target: Vector2) -> Camera2D
```

Creates a 2D camera with rotation 0 and zoom 1.

| Parameter | Type | Description |
|---|---|---|
| `offset` | `Vector2` | Screen offset. |
| `target` | `Vector2` | World target point. |

**Returns:** {Camera2D} The new camera.

## color

```morrow
fn color(r: Int, g: Int, b: Int, a: Int) -> Color
```

Creates an RGBA color from 0 to 255 channel values.

| Parameter | Type | Description |
|---|---|---|
| `a` | `Int` | Alpha channel. |
| `b` | `Int` | Blue channel. |
| `g` | `Int` | Green channel. |
| `r` | `Int` | Red channel. |

**Returns:** {Color} The new color.

## rectangle

```morrow
fn rectangle(x: Float, y: Float, width: Float, height: Float) -> Rectangle
```

Creates a rectangle from its top-left corner and size.

| Parameter | Type | Description |
|---|---|---|
| `height` | `Float` | Rectangle height. |
| `width` | `Float` | Rectangle width. |
| `x` | `Float` | Left coordinate. |
| `y` | `Float` | Top coordinate. |

**Returns:** {Rectangle} The new rectangle.

## vector2

```morrow
fn vector2(x: Float, y: Float) -> Vector2
```

Creates a 2D vector.

| Parameter | Type | Description |
|---|---|---|
| `x` | `Float` | Horizontal component. |
| `y` | `Float` | Vertical component. |

**Returns:** {Vector2} The new vector.

