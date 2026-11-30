# The mesh of a two-step flight

What `stairs_mesh` in `crates/raycast-engine/src/world_helpers.rs` builds, for a small
example: a footprint from x 0 to 0.2 and y 0 to 1, climbing east, so two steps of 0.1 each,
rising 0.5 each. `World::add_stairs` would reject these as too steep (steps are at most
`STEP_UP`, 0.1, high), but the mesh is the same shape at any size and easier to read with big
numbers.

## Side view, looking north

x to the right, z up. The numbers are the quads in the table below.

```
 z
1.0 ┤        ┌──6──┐
    │        7     │
    │        │     10
0.5 ┤  ┌──2──┘     │
    │  3           │
    │  │           │
0.0 ┤  └─────1─────┘
    0     0.1     0.2   x
```

## The quads

Each quad becomes two triangles: ten quads, twenty triangles. Corners are world x, y, z and go
round the quad's edge.

| # | Face | Corners (x, y, z) | Faces |
|---|---|---|---|
| 1 | bottom | (0,0,0) (0.2,0,0) (0.2,1,0) (0,1,0) | down |
| **Step 1** | x 0–0.1, top 0.5 | | |
| 2 | tread | (0,0,0.5) (0.1,0,0.5) (0.1,1,0.5) (0,1,0.5) | up |
| 3 | riser | (0,1,0) (0,0,0) (0,0,0.5) (0,1,0.5) | west, the way you walk in from |
| 4 | north side | (0,0,0) (0.1,0,0) (0.1,0,0.5) (0,0,0.5) | north |
| 5 | south side | (0.1,1,0) (0,1,0) (0,1,0.5) (0.1,1,0.5) | south |
| **Step 2** | x 0.1–0.2, top 1 | | |
| 6 | tread | (0.1,0,1) (0.2,0,1) (0.2,1,1) (0.1,1,1) | up |
| 7 | riser | (0.1,1,0.5) (0.1,0,0.5) (0.1,0,1) (0.1,1,1) | west; only from step 1's top up, since step 1 covers the rest |
| 8 | north side | (0.1,0,0) (0.2,0,0) (0.2,0,1) (0.1,0,1) | north, from the floor all the way up |
| 9 | south side | (0.2,1,0) (0.1,1,0) (0.1,1,1) (0.2,1,1) | south |
| 10 | back | (0.2,0,0) (0.2,1,0) (0.2,1,1) (0.2,0,1) | east; only the last step has one |

Each step is four quads: its tread, its riser and its two sides. The flight adds a bottom and
the back of the top step. Faces inside the solid, such as where step 2 meets step 1's back,
are left out. A flight of n steps is 4n + 2 quads, 8n + 4 triangles; the level's twenty steps
are 82 quads, 164 triangles.

## How it is stored

`mesh_from_quads` turns the quads into an ordinary `Mesh`, the same format an OBJ file is
parsed into:

- `positions`: the four corners of each quad, written in the file axes `bake_model` expects
  (y up, as in OBJ), so world (x, y, z) is stored as (x, z, y).
- `triangles`: corner indices `[0, 1, 2, 0, 2, 3]` for each quad.
- `normals`: the quad's facing, once per triangle corner.
- `colors`: NaN, so the model's `color` is used.

`World` then adds it as a model like any other, at the footprint's centre, scale 1, with `z`
set to the story the stairs stand on.

## Collision from the same mesh

`surface_boxes` samples the model's top every `SURFACE_STEP` (0.1): over x 0–0.1 it finds 0.5,
over x 0.1–0.2 it finds 1. Neighbouring samples of the same height merge, so the flight
collides as one box per step:

- x 0–0.1, y 0–1, z 0 to 0.5
- x 0.1–0.2, y 0–1, z 0 to 1
