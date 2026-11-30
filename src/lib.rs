// The wasm-bindgen API the TypeScript game calls. It turns JavaScript values and raw buffer
// pointers into engine types and slices, and engine results back into JavaScript values.
use engine::{story_layer, Background, Mesh, Placement, Player, TextureMap, TextureMetaMap, World};
use js_sys::Float32Array;
use raycast_engine as engine;
use std::slice::{from_raw_parts, from_raw_parts_mut};
use wasm_bindgen::prelude::*;

#[cfg(feature = "parallel")]
pub use wasm_bindgen_rayon::init_thread_pool;

// The engine's TextureType values, for TypeScript.
#[wasm_bindgen]
pub enum TextureType {
    WALL = 1,
    CEILING = 2,
    FLOOR = 3,
    ROAD = 4,
    DOOR = 5,
    TREE_CONE = 6,
    PILLAR = 7,
    BUSH1 = 8,
    TREE_VASE = 9,
    TREE_COLUMNAR = 10,
    LADY = 11,
    WINDOW = 12,
    ROOF = 13,
}

#[wasm_bindgen]
#[inline(never)]
pub fn render(
    player: &WasmPlayer, // the camera: position, view and pitch
    render_img: *mut u8,
    column_depth_array: *mut f32,
    world: &WasmWorld, // grid, sprites and models
    width: i32,
    height: i32,
    light_range: i32,
    range: i8,
    map_light: i32,
    background: &BackgroundImageWasm,
    sprites_texture_map: &WasmTextureMap, // contains textures along with angled textures
    sprites_texture_meta_map: &WasmTextureMetaMap,
    depth_array: *mut f32, // Nearest floor, ceiling, roof or mesh depth per pixel
    pass_times_array: *mut f32, // RENDER_PASS_COUNT milliseconds, one per pass in run order
) {
    let position = player.0.position();
    let pixels = width as usize * height as usize;
    let img_slice = unsafe { from_raw_parts_mut(render_img, pixels * 4) };
    let column_depth = unsafe { from_raw_parts_mut(column_depth_array, width as usize) };
    let depth = unsafe { from_raw_parts_mut(depth_array, pixels) };
    let pass_times = unsafe { from_raw_parts_mut(pass_times_array, engine::RENDER_PASS_COUNT) };

    engine::render(
        &position,
        &world.0,
        img_slice,
        column_depth,
        depth,
        pass_times,
        width,
        height,
        light_range,
        range,
        map_light,
        &background.0,
        &sprites_texture_map.0,
        &sprites_texture_meta_map.0,
        now_ms,
    );
}

// Milliseconds from the page's high-resolution clock; render runs on the main thread.
fn now_ms() -> f64 {
    web_sys::window()
        .and_then(|window| window.performance())
        .map_or(0.0, |performance| performance.now())
}

// The player as JavaScript sees it. TypeScript turns input into distances and angles and
// calls these methods; Rust applies collision and keeps the result. The getters are for
// display only.
#[wasm_bindgen]
pub struct WasmPlayer(Player);

#[wasm_bindgen]
impl WasmPlayer {
    #[wasm_bindgen(constructor)]
    pub fn new(x: f32, y: f32, z: f32, dir_x: f32, dir_y: f32, plane_x: f32, plane_y: f32) -> Self {
        Self(Player::new(x, y, z, dir_x, dir_y, plane_x, plane_y))
    }

    /// Radians to turn; positive turns left.
    pub fn rotate(&mut self, angle: f32) {
        self.0.rotate(angle);
    }

    /// World units along the view; negative walks back.
    pub fn walk(&mut self, distance: f32, world: &WasmWorld) {
        self.0.walk(distance, &world.0);
    }

    /// World units up (positive) or down, then fall_distance of gravity unless hovering.
    #[wasm_bindgen(js_name = moveVertical)]
    pub fn move_vertical(&mut self, distance: f32, fall_distance: f32, world: &WasmWorld) {
        self.0.move_vertical(distance, fall_distance, &world.0);
    }

    /// Like moveVertical, but switches hovering on first; landing switches it off.
    pub fn fly(&mut self, distance: f32, fall_distance: f32, world: &WasmWorld) {
        self.0.fly(distance, fall_distance, &world.0);
    }

    /// Screen pixels to pitch the view; positive looks up.
    pub fn look(&mut self, delta: f32) {
        self.0.look(delta);
    }

    /// Pixels to bring the pitch back towards level.
    #[wasm_bindgen(js_name = levelPitch)]
    pub fn level_pitch(&mut self, amount: f32) {
        self.0.level_pitch(amount);
    }

    #[wasm_bindgen(getter)]
    pub fn x(&self) -> f32 {
        self.0.x()
    }

    #[wasm_bindgen(getter)]
    pub fn y(&self) -> f32 {
        self.0.y()
    }

    #[wasm_bindgen(getter)]
    pub fn z(&self) -> f32 {
        self.0.z()
    }

    #[wasm_bindgen(getter)]
    pub fn dir_x(&self) -> f32 {
        self.0.dir_x()
    }

    #[wasm_bindgen(getter)]
    pub fn dir_y(&self) -> f32 {
        self.0.dir_y()
    }

    #[wasm_bindgen(getter)]
    pub fn plane_x(&self) -> f32 {
        self.0.plane_x()
    }

    #[wasm_bindgen(getter)]
    pub fn plane_y(&self) -> f32 {
        self.0.plane_y()
    }

    #[wasm_bindgen(getter)]
    pub fn pitch(&self) -> f32 {
        self.0.pitch()
    }

    #[wasm_bindgen(getter)]
    pub fn jetpack_active(&self) -> bool {
        self.0.jetpack_active()
    }

    /// The story the feet are in; above the top story, the top story.
    pub fn story(&self, world: &WasmWorld) -> usize {
        self.0.story(&world.0)
    }
}

#[wasm_bindgen]
pub struct WasmTextureMetaMap(TextureMetaMap);

#[wasm_bindgen]
impl WasmTextureMetaMap {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self(TextureMetaMap::new())
    }

    #[wasm_bindgen(js_name = populateFromArray)]
    pub fn populate_from_array(&mut self, key: i32, width: i32, height: i32, angles: u32) {
        self.0.insert(key, width, height, angles);
    }
}

#[wasm_bindgen]
pub struct WasmTextureMap(TextureMap);

#[wasm_bindgen]
impl WasmTextureMap {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self(TextureMap::new())
    }

    #[wasm_bindgen(js_name = populateFromArray)]
    pub fn populate_from_array(&mut self, key0: i32, angle: i32, sprite_data: &[u8]) {
        self.0.insert(key0, angle, sprite_data);
    }

    #[wasm_bindgen]
    pub fn count_cells(&self) -> usize {
        self.0.len()
    }
}

#[wasm_bindgen]
pub struct BackgroundImageWasm(Background);

#[wasm_bindgen]
impl BackgroundImageWasm {
    #[wasm_bindgen]
    pub fn set(
        &mut self,
        bg_img_texture: *const u8,
        texture_width: i32,
        texture_height: i32,
        screen_width: i32,
        screen_height: i32,
    ) {
        let src = unsafe {
            from_raw_parts(
                bg_img_texture,
                (texture_width * texture_height * 4) as usize,
            )
        };
        self.0.set(
            src,
            texture_width,
            texture_height,
            screen_width,
            screen_height,
        );
    }

    #[wasm_bindgen(constructor)]
    pub fn new() -> BackgroundImageWasm {
        BackgroundImageWasm(Background::new())
    }
}

// The level as JavaScript sees it: placements go in, ids come back for removing and moving
// them while the game runs. Rendering and movement read the world directly.
#[wasm_bindgen]
pub struct WasmWorld(World);

#[wasm_bindgen]
impl WasmWorld {
    /// A size by size grid with the given number of stories, each one world unit tall.
    #[wasm_bindgen(constructor)]
    pub fn new(size: usize, stories: usize) -> Self {
        Self(World::new(size, stories))
    }

    /// An area, segment, sprite, model or stairs placement as built by levelBuilder.ts.
    /// Returns its id (stairs get a model's), or 0 for areas, which cannot be removed. Throws
    /// when the grid cannot hold it.
    pub fn add(&mut self, placement: JsValue) -> Result<u32, JsError> {
        let placement: Placement = serde_wasm_bindgen::from_value(placement)
            .map_err(|error| JsError::new(&error.to_string()))?;
        self.0.add(placement).map_err(|error| JsError::new(&error))
    }

    /// A model's geometry in its file's own axes, uploaded once and placed by the returned
    /// id: x, y, z per vertex; three vertex indices per triangle; x, y, z normal per
    /// triangle corner; r, g, b per triangle, NaN where it has no material colour.
    #[wasm_bindgen(js_name = addMesh)]
    pub fn add_mesh(
        &mut self,
        positions: &[f64],
        triangles: &[u32],
        normals: &[f64],
        colors: &[f32],
    ) -> u32 {
        self.0.add_mesh(Mesh {
            positions: positions.to_vec(),
            triangles: triangles.to_vec(),
            normals: normals.to_vec(),
            colors: colors.to_vec(),
        })
    }

    /// Removes any placement but an area; false if the id is unknown.
    pub fn remove(&mut self, id: u32) -> bool {
        self.0.remove(id)
    }

    /// Moves a sprite or model to world x/y; false for walls, doors, windows or unknown ids.
    #[wasm_bindgen(js_name = move)]
    pub fn move_to(&mut self, id: u32, x: f64, y: f64) -> bool {
        self.0.move_to(id, x, y)
    }

    #[wasm_bindgen(getter)]
    pub fn size(&self) -> usize {
        self.0.size()
    }

    #[wasm_bindgen(getter)]
    pub fn stories(&self) -> usize {
        self.0.stories()
    }

    /// A copy of one story's packed grid, row-major; see gridMap.ts for the bit layout.
    pub fn grid(&self, story: usize) -> js_sys::BigUint64Array {
        let layer = story_layer(self.0.grid(), self.0.size(), story as i32);
        js_sys::BigUint64Array::from(layer)
    }
}

#[wasm_bindgen]
pub struct WasmUint8Array(Vec<u8>);

#[wasm_bindgen]
impl WasmUint8Array {
    #[wasm_bindgen(constructor)]
    pub fn new(size: usize) -> Self {
        let buffer = vec![0; size];
        Self { 0: buffer }
    }

    #[wasm_bindgen(getter, js_name = buffer)]
    pub fn buffer(&mut self) -> js_sys::Uint8Array {
        unsafe { js_sys::Uint8Array::view_mut_raw(self.0.as_mut_ptr(), self.0.len()) }
    }

    #[wasm_bindgen(getter, js_name = ptr)]
    pub fn ptr(&mut self) -> *mut u8 {
        self.0.as_mut_ptr()
    }

    // set data from a JavaScript Uint8Array
    #[wasm_bindgen]
    pub fn set(&mut self, data: js_sys::Uint8Array) {
        let len = self.0.len().min(data.length() as usize);
        self.0[..len].copy_from_slice(&data.to_vec()[..len]);
    }
}

#[wasm_bindgen]
pub struct WasmFloat32Array {
    buffer: Vec<f32>,
}

#[wasm_bindgen]
impl WasmFloat32Array {
    #[wasm_bindgen(constructor)]
    pub fn new(size: usize) -> Self {
        Self {
            buffer: vec![0.0; size],
        }
    }

    #[wasm_bindgen(getter, js_name = buffer)]
    pub fn buffer(&mut self) -> Float32Array {
        unsafe { Float32Array::view_mut_raw(self.buffer.as_mut_ptr(), self.buffer.len()) }
    }

    #[wasm_bindgen(getter, js_name = ptr)]
    pub fn ptr(&mut self) -> *mut f32 {
        self.buffer.as_mut_ptr()
    }

    #[wasm_bindgen]
    pub fn set(&mut self, data: Float32Array) {
        let len = self.buffer.len().min(data.length() as usize);
        self.buffer[..len].copy_from_slice(&data.to_vec()[..len]);
    }
}

#[cfg(test)]
#[path = "tests/texture_type.rs"]
mod texture_type_tests;
