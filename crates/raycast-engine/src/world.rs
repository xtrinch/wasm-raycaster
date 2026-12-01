// The level, kept in Rust: areas, walls, doors, windows, pillars, sprites, models and stairs, each
// added with an id so it can be removed or moved while the game runs. Every edit re-encodes
// only the cells it touches into the packed grid that rendering and movement read; the bit
// layout is documented in gridMap.ts. Positions are world units (one cell is 1 by 1);
// wall, door and window geometry must use multiples of 0.1, the grid's precision. The world
// has a fixed number of stories, each one unit tall: story k runs from z = k to k + 1, and
// its areas and segments are packed into its own layer of the grid.

use crate::helpers::{
    footprint_cells, get_bits, has_bit_set, Cell, CollisionCells, Sprite, Terrain,
};
use crate::world_helpers::*;
use crate::{slab_at, STEP_UP};
#[cfg(test)]
use serde::Deserialize;
use std::collections::HashMap;

// Plane mask bits, per cell. Bit k is set when plane k has a full surface over the cell: for
// the ground, k = 0, its floor or road; above it, the slab between stories k - 1 and k. Bit
// PLANE_FOOTPRINT_BIT + k is set when it has none, but walls stand under the plane there: on
// the ground their bottoms, above it the tops of story k - 1's walls, whose slab caps reach
// the plane.
pub const PLANE_FOOTPRINT_BIT: u32 = 32;

pub struct World {
    size: usize,
    stories: usize,
    grid: Vec<u64>, // packed cells: a row-major size by size layer per story, ground first
    cells: Vec<CellState>, // aligned with grid
    // For each cell (row-major, size by size), which horizontal surfaces the floor pass can draw
    // there, one bit per plane: see PLANE_FOOTPRINT_BIT. Updated whenever a cell changes.
    plane_masks: Vec<u64>,
    // Every cell's plane mask ORed together: the surfaces drawn anywhere at all.
    planes_used: u64,
    items: HashMap<u32, Item>,
    next_id: u32,
    meshes: Vec<Mesh>,
    sprites: HashMap<Cell, CellSprites>, // sprites standing in each cell
    models: HashMap<Cell, Vec<u32>>,     // ids of the models whose footprint touches each cell
    solids: CollisionCells,              // collision boxes of models, by model id
}

impl World {
    pub fn new(size: usize, stories: usize) -> Self {
        assert!(stories >= 1, "a world needs at least one story");
        // Plane masks hold planes 0 to stories in 32 bits each.
        assert!(stories <= 31, "a world has at most 31 stories");
        Self {
            size,
            stories,
            grid: vec![0; size * size * stories],
            cells: vec![CellState::default(); size * size * stories],
            plane_masks: vec![0; size * size],
            planes_used: 0,
            items: HashMap::new(),
            next_id: 1,
            meshes: Vec::new(),
            sprites: HashMap::new(),
            models: HashMap::new(),
            solids: CollisionCells::new(),
        }
    }

    // Returns the new item's id, or 0 for areas, which only set flags and cannot be removed.
    pub fn add(&mut self, placement: Placement) -> Result<u32, String> {
        match placement {
            Placement::Area(area) => self.set_area(area).map(|_| 0),
            Placement::Segment(segment) => self.add_segment(segment),
            Placement::Sprite(placement) => Ok(self.add_sprite(placement)),
            Placement::Model(model) => self.add_model(model),
            Placement::Stairs(stairs) => self.add_stairs(stairs),
        }
    }

    pub fn set_area(&mut self, area: Area) -> Result<(), String> {
        let mut indexes = Vec::new();
        for y in area.y..area.y + area.h {
            for x in area.x..area.x + area.w {
                indexes.push(self.index(x as i64, y as i64, area.story, "area")?);
            }
        }
        let flags = Flags {
            floor: area.floor,
            ceiling: area.ceiling,
            road: area.road,
        };
        for index in indexes {
            self.cells[index].flags = flags;
            self.encode(index);
        }
        Ok(())
    }

    // Splits the segment into the cells it crosses. Nothing changes unless every cell it
    // touches can still hold its segments.
    pub fn add_segment(&mut self, segment: Segment) -> Result<u32, String> {
        let what = format!(
            "{} at ({}, {})",
            match segment.kind {
                SegmentKind::Wall => "wall",
                SegmentKind::Door => "door",
                SegmentKind::Window => "window",
            },
            segment.x,
            segment.y
        );
        let east = segment.direction == Direction::East;
        let position = format!("{what} position");
        let across = tenths(if east { segment.x } else { segment.y }, &position)?;
        let along = tenths(if east { segment.y } else { segment.x }, &position)?;
        let length = tenths(segment.length, &format!("{what} length"))?;
        let thickness = tenths(segment.thickness, &format!("{what} thickness"))?;
        if length <= 0 {
            return Err(format!("{what} needs a positive length"));
        }

        // A flat segment on a cell line goes into the cell after the line.
        let across_pieces = if thickness > 0 {
            split_range(across, thickness)
        } else {
            let cell = across.div_euclid(10);
            vec![(cell, across - cell * 10, 0)]
        };

        let id = self.next_id;
        let mut placed: Vec<(usize, Piece)> = Vec::new();
        for &(across_cell, offset, size) in &across_pieces {
            for (along_cell, start, piece_length) in split_range(along, length) {
                let (x, y) = if east {
                    (across_cell, along_cell)
                } else {
                    (along_cell, across_cell)
                };
                let index = self.index(x, y, segment.story, &what)?;
                placed.push((
                    index,
                    Piece {
                        id,
                        kind: segment.kind,
                        direction: segment.direction,
                        offset: offset as u64,
                        thickness: size as u64,
                        length: piece_length as u64,
                        start: start as u64,
                    },
                ));
            }
        }

        // Check every touched cell before changing any of them.
        let mut updates = Vec::with_capacity(placed.len());
        for &(index, piece) in &placed {
            let mut pieces = self.cells[index].pieces.clone();
            pieces.push(piece);
            let layer = self.size * self.size;
            let mut where_ = format!(
                "cell ({}, {})",
                index % self.size,
                index % layer / self.size
            );
            if index >= layer {
                where_ += &format!(" of story {}", index / layer);
            }
            if pieces.len() > 3 {
                return Err(format!(
                    "{where_} needs {} segments; a cell holds at most 3",
                    pieces.len()
                ));
            }
            let value = encode_any_order(self.cells[index].flags, &pieces)
                .map_err(|error| format!("{where_}: {error}"))?;
            updates.push((index, pieces, value));
        }

        for (index, pieces, value) in updates {
            self.cells[index].pieces = pieces;
            self.grid[index] = value;
            self.update_plane_mask(index);
        }
        self.next_id += 1;
        self.items.insert(
            id,
            Item::Segment {
                cells: placed.iter().map(|&(index, _)| index).collect(),
            },
        );
        Ok(id)
    }

    // Sprites may stand outside the grid.
    pub fn add_sprite(&mut self, placement: SpritePlacement) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        let sprite = Sprite {
            x: placement.x as f32,
            y: placement.y as f32,
            fract: 0.,
            dx: 0.,
            dy: 0.,
            angle: placement.angle as f32 as i32,
            // Sprite heights are percentages of one wall height.
            height: (placement.height * 100.0) as f32 as i32,
            r#type: placement.texture,
            column: 0,
            distance: 0.,
            distance_fixed: 0,
            z: placement.z as f32,
        };
        let cell = self.place_sprite(id, sprite);
        self.items.insert(id, Item::Sprite { cell });
        id
    }

    pub fn add_mesh(&mut self, mesh: Mesh) -> u32 {
        self.meshes.push(mesh);
        (self.meshes.len() - 1) as u32
    }

    pub fn add_model(&mut self, model: Model) -> Result<u32, String> {
        let mesh = self
            .meshes
            .get(model.mesh as usize)
            .ok_or_else(|| format!("model mesh {} was never added", model.mesh))?;
        let placed = bake_model(mesh, model);
        let id = self.next_id;
        self.next_id += 1;
        self.register_model(id, &placed);
        self.items.insert(id, Item::Model(placed));
        Ok(id)
    }

    // Builds a flight of stairs as a model with surface collision, so it is drawn, culled,
    // removed and moved like any model, and its steps collide as their own boxes. Returns the
    // model's id. Nothing changes unless the stairs fit the grid and their steps are no higher
    // than the feet climb by walking (STEP_UP), so the run must be at least one story high.
    pub fn add_stairs(&mut self, stairs: Stairs) -> Result<u32, String> {
        let what = format!("stairs from ({}, {})", stairs.from.x, stairs.from.y);
        let corner = |point: Point| -> Result<(i64, i64), String> {
            let position = format!("{what} corner");
            Ok((tenths(point.x, &position)?, tenths(point.y, &position)?))
        };
        let (from, to) = (corner(stairs.from)?, corner(stairs.to)?);
        let (min, max) = (
            (from.0.min(to.0), from.1.min(to.1)),
            (from.0.max(to.0), from.1.max(to.1)),
        );
        if min.0 == max.0 || min.1 == max.1 {
            return Err(format!("{what} need a footprint with an area"));
        }
        // Every cell the footprint touches must be in the grid, on a story that exists.
        for (x, y) in [min, (max.0 - 1, max.1 - 1)] {
            self.index(x.div_euclid(10), y.div_euclid(10), stairs.story, &what)?;
        }
        let run = match stairs.up {
            Compass::East | Compass::West => max.0 - min.0,
            Compass::North | Compass::South => max.1 - min.1,
        };
        // One step per tenth of the run, together rising one story.
        if 1.0 / run as f32 > STEP_UP + 1e-6 {
            return Err(format!(
                "{what} have {run} steps of {:.3}; steps are at most {STEP_UP} high, so the run \
                 needs at least {} steps (a length of {})",
                1.0 / run as f32,
                (1.0 / STEP_UP).ceil(),
                (1.0 / STEP_UP).ceil() / 10.0
            ));
        }
        // Like any added mesh, it stays in the mesh list if the stairs are removed.
        let mesh = self.add_mesh(stairs_mesh(min, max, stairs.up));
        self.add_model(Model {
            mesh,
            x: (min.0 + max.0) as f64 / 20.0,
            y: (min.1 + max.1) as f64 / 20.0,
            z: stairs.story as f64,
            scale: 1.0,
            height: None,
            angle: 0.0,
            color: stairs.color,
            collision: ModelCollision::Surface,
        })
    }

    // Removes any placement but an area; false if the id is unknown.
    pub fn remove(&mut self, id: u32) -> bool {
        let Some(item) = self.items.remove(&id) else {
            return false;
        };
        match item {
            Item::Segment { cells } => {
                for index in cells {
                    self.cells[index].pieces.retain(|piece| piece.id != id);
                    self.encode(index);
                }
            }
            Item::Sprite { cell } => self.unplace_sprite(id, cell),
            Item::Model(placed) => self.unregister_model(id, &placed),
        }
        true
    }

    // Moves a sprite or model to world x/y; false for walls, doors, windows or unknown ids.
    pub fn move_to(&mut self, id: u32, x: f64, y: f64) -> bool {
        match self.items.get(&id) {
            Some(&Item::Sprite { cell }) => {
                let index = self.sprites[&cell].ids.iter().position(|&i| i == id);
                let mut sprite = self.sprites[&cell].sprites[index.unwrap()].clone();
                self.unplace_sprite(id, cell);
                sprite.x = x as f32;
                sprite.y = y as f32;
                let cell = self.place_sprite(id, sprite);
                self.items.insert(id, Item::Sprite { cell });
                true
            }
            Some(Item::Model(placed)) => {
                let model = Model {
                    x,
                    y,
                    ..placed.model
                };
                let Some(Item::Model(old)) = self.items.remove(&id) else {
                    unreachable!()
                };
                self.unregister_model(id, &old);
                let placed = bake_model(&self.meshes[model.mesh as usize], model);
                self.register_model(id, &placed);
                self.items.insert(id, Item::Model(placed));
                true
            }
            _ => false,
        }
    }

    pub fn size(&self) -> usize {
        self.size
    }

    pub fn stories(&self) -> usize {
        self.stories
    }

    // Every story's layer, ground first; story_layer picks one out.
    pub fn grid(&self) -> &[u64] {
        &self.grid
    }

    // Each cell's plane mask, row-major; see PLANE_FOOTPRINT_BIT.
    pub fn plane_masks(&self) -> &[u64] {
        &self.plane_masks
    }

    // The bits of every cell's plane mask together: the surfaces drawn anywhere.
    pub fn planes_used(&self) -> u64 {
        self.planes_used
    }

    pub fn sprites_at(&self, cell: &Cell) -> &[Sprite] {
        self.sprites
            .get(cell)
            .map_or(&[], |in_cell| in_cell.sprites.as_slice())
    }

    pub fn models_at(&self, cell: &Cell) -> &[u32] {
        self.models
            .get(cell)
            .map_or(&[], |models| models.as_slice())
    }

    // Whether a sprite or a model occupies the cell, so rays should record it.
    pub fn occupied(&self, cell: &Cell) -> bool {
        self.sprites.contains_key(cell) || self.models.contains_key(cell)
    }

    // A model's world-space triangles, MESH_TRIANGLE_STRIDE floats each.
    pub fn model_triangles(&self, id: u32) -> Option<&[f32]> {
        match self.items.get(&id) {
            Some(Item::Model(placed)) => Some(&placed.triangles),
            _ => None,
        }
    }

    // A model's lowest and highest points in world units.
    pub fn model_heights(&self, id: u32) -> Option<(f32, f32)> {
        match self.items.get(&id) {
            Some(Item::Model(placed)) => Some((placed.model.z as f32, placed.top)),
            _ => None,
        }
    }

    pub fn solids(&self) -> &CollisionCells {
        &self.solids
    }

    // What movement collides with and stands on.
    pub fn terrain(&self) -> Terrain<'_> {
        Terrain {
            grid: &self.grid,
            size: self.size,
            stories: self.stories,
            solids: &self.solids,
        }
    }

    fn index(&self, x: i64, y: i64, story: usize, what: &str) -> Result<usize, String> {
        let size = self.size as i64;
        if x < 0 || y < 0 || x >= size || y >= size {
            return Err(format!(
                "{what} reaches cell ({x}, {y}) outside the {size}x{size} grid"
            ));
        }
        if story >= self.stories {
            return Err(format!(
                "{what} is on story {story}, but the world has {} stories",
                self.stories
            ));
        }
        Ok(story * self.size * self.size + (y * size + x) as usize)
    }

    // Re-packs a cell whose flags changed or which lost a segment. Any one or two segments
    // fit a cell, so a cell that held its segments before always holds them after.
    fn encode(&mut self, index: usize) {
        let cell = &self.cells[index];
        self.grid[index] = encode_any_order(cell.flags, &cell.pieces)
            .expect("a cell's remaining segments always fit");
        self.update_plane_mask(index);
    }

    // Recomputes the plane mask of the cell at a grid index (in any story's layer), with the
    // same coverage rules the floor pass draws by, then planes_used.
    fn update_plane_mask(&mut self, index: usize) {
        let layer = self.size * self.size;
        let cell = index % layer;
        let value_in = |story: usize| {
            if story < self.stories {
                self.grid[story * layer + cell]
            } else {
                0
            }
        };
        let has_walls = |value: u64| value == 1 || get_bits(value, 12) > 0;
        let mut mask = 0u64;
        // The ground: its floor or road over the whole cell, else wall bottoms.
        let ground = value_in(0);
        if has_bit_set(ground, 1) || has_bit_set(ground, 3) {
            mask |= 1;
        } else if has_walls(ground) {
            mask |= 1 << PLANE_FOOTPRINT_BIT;
        }
        // Plane k above it: the slab over the whole cell, else the tops of story k - 1's walls.
        for plane in 1..=self.stories {
            let (below, above) = (value_in(plane - 1), value_in(plane));
            if slab_at(below, above) {
                mask |= 1 << plane;
            } else if has_walls(below) {
                mask |= 1 << (PLANE_FOOTPRINT_BIT as usize + plane);
            }
        }
        self.plane_masks[cell] = mask;
        self.planes_used = self.plane_masks.iter().fold(0, |used, mask| used | mask);
    }

    fn place_sprite(&mut self, id: u32, sprite: Sprite) -> Cell {
        let cell = (sprite.x.floor() as i32, sprite.y.floor() as i32);
        let in_cell = self.sprites.entry(cell).or_default();
        in_cell.sprites.push(sprite);
        in_cell.ids.push(id);
        cell
    }

    fn unplace_sprite(&mut self, id: u32, cell: Cell) {
        let in_cell = self.sprites.get_mut(&cell).unwrap();
        let index = in_cell.ids.iter().position(|&i| i == id).unwrap();
        in_cell.sprites.remove(index);
        in_cell.ids.remove(index);
        if in_cell.ids.is_empty() {
            self.sprites.remove(&cell);
        }
    }

    fn register_model(&mut self, id: u32, placed: &PlacedModel) {
        let [min_x, min_y, max_x, max_y] = placed.footprint;
        for cell in footprint_cells(min_x, min_y, max_x, max_y) {
            self.models.entry(cell).or_default().push(id);
        }
        if !placed.collision.is_empty() {
            self.solids.insert(id, placed.collision.clone());
        }
    }

    fn unregister_model(&mut self, id: u32, placed: &PlacedModel) {
        let [min_x, min_y, max_x, max_y] = placed.footprint;
        for cell in footprint_cells(min_x, min_y, max_x, max_y) {
            if let Some(ids) = self.models.get_mut(&cell) {
                ids.retain(|&other| other != id);
                if ids.is_empty() {
                    self.models.remove(&cell);
                }
            }
        }
        self.solids.remove(id);
    }
}

#[cfg(test)]
#[path = "tests/world.rs"]
mod world_tests;
