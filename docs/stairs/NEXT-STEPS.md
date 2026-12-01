# Stairs

Stairs are authored as placements and built by `World` as models: a generated mesh, drawn by
the mesh pass like any model, with collision sampled from that mesh. The first plan, steps as
walls with heights in the grid, was dropped: a cell holds three wall slots, a stair has ten
steps per cell, and drawing many short walls would multiply the sprite pass's per-row work.
The previous prototype is saved on `stairs-roof-prototype`.

```ts
stairs({ from: { x: 6, y: 3 }, to: { x: 7, y: 5 }, up: "south" })
```

`from` and `to` are opposite corners of the footprint (multiples of 0.1), `up` is the
direction the stairs climb, and `story` (default 0) is the floor they start on. There is one
step per 0.1 of run, rising one story in total; steps are at most 0.1 high.
[mesh-example.md](mesh-example.md) walks through the mesh and collision boxes of a
two-step flight.

## 1. Walkable stairs as generated models

- [x] Models get a collision option: `none`, `box` (the old `solid`), or `surface`, which
      samples the top of the placed triangles every 0.1 into merged boxes.
- [x] `CollisionCells` keeps several boxes per model.
- [x] A `stairs` placement; `World::add_stairs` generates the mesh and places it as a model
      with `surface` collision, so it is drawn, culled, removed and moved like any model.
- [x] Walking climbs and follows steps up to `STEP_UP` (0.1), in substeps of 0.05, and stops
      where the eyes would hit the ceiling. Support from model boxes uses the player's radius.
- [x] Stairs in the level's ceiling gap; tests for building, walking, landing and blocking;
      a snapshot from below.

## 2. Textured models

- [ ] Add texture coordinates and a texture per triangle to the model triangle format, with
      perspective-correct texturing in the mesh pass's fill; untextured triangles keep the
      flat-colour loop.
- [ ] Texture the stairs, with world-aligned coordinates so treads line up with floors; give
      treads the floor's lighting so the top tread matches the floor beside it.
- [ ] Measure the triangle-setup cost of the larger triangle format with the women in view.

## Later

- [ ] Smooth the camera height while climbing, so each step does not jolt the view.
- [ ] Landings and half flights: stairs rising less than one story.
- [ ] Open stairs with a walkable space under them.
- [ ] Show stairs on the minimap.
- [ ] Reduce the mesh pass's cost when a model fills much of the screen, for example by
      skipping triangles hidden behind nearer ones per screen tile.

Finish and review each step before starting the next. Keep comments short and describe packed
fields in plain terms.
