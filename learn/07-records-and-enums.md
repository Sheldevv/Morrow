# Lesson 7 — Records and enums

## Records: related values together

A **record** groups named fields into one value. First describe the shape with
`type`, then create a value that matches it:

```morrow
type Book = {
    title: Text
    pages: Int
    finished: Bool
}

fn main() {
    var book: Book = {
        title: "The Morrow Guide",
        pages: 120,
        finished: false
    }
    print(book.title)
    book.finished = true
    print("Finished: {book.finished}")
}
```

Fields are accessed with a dot: `book.title`. A field can be changed only when
the value itself is a `var`.

Multiline record values need a comma after each field except the last.

## Methods

A function that belongs to a type is called a **method**. Add one with
`extend`. `view` means the method only reads the value; `mut` means it may
change the value.

```morrow
type Counter = {
    label: Text
    count: Int
}

extend Counter {
    fn increment(self: mut Counter) {
        self.count += 1
    }

    fn report(self: view Counter) -> Text {
        return "{self.label}: {self.count}"
    }
}

fn main() {
    var counter: Counter = { label: "clicks", count: 0 }
    counter.increment()
    counter.increment()
    print(counter.report())
}
```

Calling a method uses a dot too: `counter.increment()`. Inside the method,
`self` is the value you called it on.

## Lists of records

Records and lists work well together:

```morrow
type Student = {
    name: Text
    score: Int
}

fn main() {
    let students = [
        Student { name: "Ada", score: 90 },
        Student { name: "Linus", score: 72 }
    ]
    for student in students {
        print("{student.name} scored {student.score}")
    }
}
```

## Enums: one of several choices

An **enum** is a type that holds one of a fixed set of cases. Each case can
carry extra data.

```morrow
enum Shape {
    Circle(radius: Float)
    Rectangle(width: Float, height: Float)
}

fn area(shape: view Shape) -> Float {
    return match shape {
        .Circle(radius) => 3.14159265 * radius * radius
        .Rectangle(width, height) => width * height
    }
}

fn main() {
    let shapes = [
        Shape.Circle(2.0),
        Shape.Rectangle { width: 3.0, height: 4.0 }
    ]
    for shape in shapes {
        print("{area(shape):.2}")
    }
}
```

`match` looks at the enum value and chooses the matching arm. Every case must
be covered. This is a good way to store data that has different shapes.

Practice: add a `Triangle(base: Float, height: Float)` case, give it an area
formula, and add it to the `shapes` list.
