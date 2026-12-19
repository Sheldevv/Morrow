# Raylib Flappy Bird

A small, complete Flappy Bird-style game written in Morrow against the bundled
`raylib` package. It uses raylib `Texture2D` values returned by `LoadTexture`,
passes `Texture2D`, `Rectangle`, `Vector2`, `Color` and `Font` values to C
functions, and calls raylib helpers that return structs and collision results.

```bash
morrow build --fused-vm --target all --assets assets -o flappybird src/main.morrow
./flappybird-linux-x86_64               # Linux host runtime
# On Windows: flappybird-windows-x86_64.exe
```

When started without arguments, the game runs interactively: Space or the left
mouse button flaps, and the bird falls, scores and collides with pipes and the
ground. Pass `--test` to run a deterministic automated 420-frame play session
(autoplay, screenshot saved as `flappy_bird_test.png`, prints a summary and
exits), or `--auto` for interactive autoplay. Pass `--frames N` to stop after a
fixed number of frames.
