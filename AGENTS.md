# Working in this repository

## Before proposing a change
- Read `docs/architecture.md` first. Its "Visibility: what is already culled" section
  lists every place work is already skipped; models and sprites, for example, are already
  culled per grid cell by the wall rays.
- Read the function you want to change, not only its call site, and check the doc's claims
  against the code. Update the doc in the same change when behavior it describes changes.
- If a name does not say what the thing holds, rename it in the same change rather than
  documenting the mismatch.
- Weigh a saving by what the work scales with (see the doc's cost model): per-frame
  bookkeeping that runs a few hundred times is noise next to per-pixel loops.
- Label estimates as estimates. Measure with the HUD's per-pass timings (milliseconds,
  averaged over 60 updates) and report measured numbers separately from expectations.

## Architecture
- The `raycast-engine` crate in `crates/raycast-engine/` owns the CPU raycaster, `World`
  and collision queries. It must not depend on wasm-bindgen, js-sys or web-sys, and must
  build on stable Rust; pass in anything it needs from the browser, as with the clock
  `render` takes for the pass timings. It will later move to its own repository.
- The root crate (`src/lib.rs`) holds only the wasm-bindgen API the TypeScript app calls:
  it turns JavaScript values and buffer pointers into engine types and slices.
- Keep rendering data structs and enums in `crates/raycast-engine/src/helpers.rs`,
  alongside the existing types; keep rendering behavior in
  `crates/raycast-engine/src/lib.rs` unless a separate move is requested.
- Keep movement physics and collision decisions in Rust: wall blocking, roof
  support, ceiling limits, landing and gravity. The engine's `Player` owns the
  player's position, view, pitch and hover state and changes them only through its
  methods. TypeScript handles input and calls those methods; it keeps a copy of the
  position for display only. Do not duplicate collision rules there.
- Calculate requested movement distances from speed and frame time in TypeScript;
  pass distances into Rust, as with `walk`, rather than passing frame time.
- `packages/app/src/vector-game/game/` owns the TypeScript game state, input,
  texture loading and persistent WASM buffers. React renders the canvas and HUD.
- The world grid is a row-major packed `u64` map, encoded by `World` in
  `crates/raycast-engine/src/world.rs`.
  Preserve its wall, door, window and floor/ceiling bit layout; see the comments in
  `gridMap.ts`.
- Author geometry, sprites and models as placements in `level.ts`; `World` compiles
  them into the grid, which is the only runtime geometry. Change the level at runtime
  only through `World` (add, remove, move); do not hand-edit grid cells.
- The grid has one layer per story, ground first, all in the same bit layout. Floor
  bit 1 controls a story's floor; ceiling bit 2 controls both the ceiling underside and
  roof top. Either one makes the slab between two stories, which `slab_at` decides for
  rendering and movement alike. Every roof and ceiling is a slab one thin wall thick
  (`SLAB_THICKNESS`), filling the top of the story below it, so floors and roof tops stay
  at whole heights. Every wall, door, window and pillar reaches its story's top: its face
  stops one slab thickness short and a slab caps it, slab above it or not. A wall shorter
  than its story would get no cap. Wall bottoms and tops use the same wall footprint check.
- Wall directions 1/2/3 use consecutive bits 6/7/8; window flags 1/2 use bits
  9/10. Bit 11 is reserved; wall count and geometry stay at bits 12-63.
- The previous stairs/roof prototype is saved on `stairs-roof-prototype`.
  Follow `docs/stairs/NEXT-STEPS.md` for the stairs plan. Stairs are placements that
  `World` builds as models with surface collision; do not pack them into grid cells.
- G/H ascend and descend; releasing both hovers until landing. Roof coverage is
  shared by Rust rendering and movement queries, including thin-wall tops.
- Player x/y/z and movement distances use world units: one cell is 1 by 1,
  ground is z=0 and story k runs from z=k to k+1, so wall tops are whole numbers.
  Scale z by canvas height only during rendering projection; collision must not
  depend on canvas size.
- A world has a fixed number of stories, each one unit tall, set when it is built.
  Players reach other stories by stairs through gaps in the slabs, or by flying
  through the gaps (see `docs/stairs/NEXT-STEPS.md`).
- Generated bindings live in `packages/app/wasm/` (gitignored). Rebuild them
  whenever a Rust export changes; do not hand-edit generated files.

## Commands and checks
- Install frontend dependencies with `pnpm install`.
- `pnpm run build:wasm` builds the threaded WASM module; requires wasm-pack,
  nightly Rust, rust-src and the wasm32-unknown-unknown target.
- `pnpm run build:app` type-checks and builds the frontend.
- `pnpm run dev` serves Vite with cross-origin isolation for WASM threads.
- `pnpm run measure [url]` reads the HUD's per-pass timings in headless Edge or Chrome
  from a running dev server, at four headings, and saves a screenshot of each.
- `cargo fmt --all --check` checks Rust formatting in both crates. Use targeted tests for geometry
  and movement changes, then check the production build where tools permit.
- Keep new Rust test bodies in the crate's `src/tests/`; implementation files only
  declare their test modules with `#[cfg(test)]` and `#[path = "tests/..."]`.
- Keep changes limited to the requested feature or fix; avoid optional refactoring
  and leave existing tests and unrelated code in place.
- `cargo test` runs the Rust tests of both crates, including snapshot tests that compare
  `render` output with reference PNGs. After an intended rendering change, regenerate them
  with `UPDATE_SNAPSHOTS=1 cargo test snapshot` and look at the images before committing.
  Add targeted checks as each new feature is implemented.
- `cargo +stable test -p raycast-engine` checks that the engine still builds and passes
  on stable Rust.
- Verify rendering and navigation in a browser when possible. Report toolchain
  limitations and distinguish measured FPS from performance expectations.

## Pull requests
- Describe the code changes in detail, file by file: for each changed function, type or
  constant, what it does now and why. A reviewer should be able to follow the diff from
  the description alone.
- Show how a new feature is configured or used, with an example from the level or API.
- Report measured performance against `main` with its method, and say what each number
  means (for example "ms per frame; +2% is 2% slower"). Keep estimates separate.
- List the tests added or changed, and what was checked in the browser.
- Keep the description current: update it when later commits change the code.

## Rendering and gameplay changes
- Keep pixel loops in Rust and retain Rayon parallelism. Allocate large buffers
  once in `Camera`, not each frame. Upload static geometry once at initialization.
- Clip geometry against the near plane and screen before rasterization. Depth
  must resolve stairs, roofs, walls and sprites together, including roof views.
- Reuse textures for geometric features. A sprite is not a walkable
  staircase. Share collision/support geometry with rendering.
- Substep movement after slow frames to avoid tunnelling. Keep ground interiors,
  doors and windows usable when adding elevated movement.
- Keep changes scoped; do not commit build output, dependencies or secrets.
