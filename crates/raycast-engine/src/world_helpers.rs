// Placement types and the pure pieces of World: snapping to the grid's 0.1 precision,
// splitting segments into cells, packing cells (layout in gridMap.ts) and baking models.

use crate::helpers::{Cell, CollisionBox, Sprite};
use serde::Deserialize;
use smallvec::SmallVec;
use std::f64::consts::PI;

#[derive(Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum SegmentKind {
    Wall,
    Door,
    Window,
}

#[derive(Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    East,  // runs along y
    North, // runs along x
}

// Floor, ceiling/roof and road flags for whole cells of one story; later areas replace
// earlier flags.
#[derive(Deserialize, Clone, Copy, Debug)]
pub struct Area {
    pub x: i32, // whole cells
    pub y: i32,
    pub w: i32,
    pub h: i32,
    #[serde(default)]
    pub floor: bool,
    #[serde(default)]
    pub ceiling: bool,
    #[serde(default)]
    pub road: bool,
    #[serde(default)]
    pub story: usize, // 0 is the ground story; its floor is the ground
}

// A wall, door or window; pillars are square walls.
#[derive(Deserialize, Clone, Copy, Debug)]
pub struct Segment {
    pub kind: SegmentKind,
    pub direction: Direction,
    pub x: f64, // low corner; thickness extends towards +x (east) or +y (north)
    pub y: f64,
    pub length: f64,
    pub thickness: f64,
    #[serde(default)]
    pub story: usize, // runs from the story's floor to its ceiling
}

#[derive(Deserialize, Clone, Copy, Debug)]
pub struct SpritePlacement {
    pub x: f64,
    pub y: f64,
    pub texture: i32, // TextureType
    pub height: f64,  // multiplier of one wall height
    pub angle: f64,   // 0-360
    #[serde(default)]
    pub z: f64, // height of its bottom in world units; a story's floor is at its number
}

// How a placed model blocks movement. Feet can stand on the top of whatever blocks.
#[derive(Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum ModelCollision {
    None,    // drawn only
    Box,     // one box: the model's footprint, up to its top
    Surface, // the model's top surface, sampled every SURFACE_STEP, solid down to its bottom
}

// A placed mesh; it blocks movement as its collision says.
#[derive(Deserialize, Clone, Copy, Debug)]
pub struct Model {
    pub mesh: u32, // id from add_mesh
    pub x: f64,    // centre of the model's footprint
    pub y: f64,
    pub z: f64,              // height of the model's lowest point
    pub scale: f64,          // ignored when height is set
    pub height: Option<f64>, // scale the model to exactly this tall, in world units
    pub angle: f64, // degrees around the vertical axis; 0 faces the file's front (+Z) towards +y
    pub color: [f64; 3], // 0-1, for triangles without a material colour
    pub collision: ModelCollision,
}

// A compass direction on the grid: north is -y (the way the player spawns facing), east +x.
#[derive(Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Compass {
    North,
    East,
    South,
    West,
}

#[derive(Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

// A straight, solid flight of stairs from a story's floor up to the floor above. World builds
// it as a model: one step per 0.1 of its run, each rising one story divided by the steps.
#[derive(Deserialize, Clone, Copy, Debug)]
pub struct Stairs {
    pub from: Point, // opposite corners of the footprint, in either order; multiples of 0.1
    pub to: Point,
    pub up: Compass, // the direction the stairs climb
    #[serde(default)]
    pub story: usize, // the story whose floor the bottom step stands on
    pub color: [f64; 3], // 0-1
}

// The placements built by levelBuilder.ts, tagged by their "type" field.
#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Placement {
    Area(Area),
    Segment(Segment),
    Sprite(SpritePlacement),
    Model(Model),
    Stairs(Stairs),
}

// A model's geometry in its file's own axes (OBJ is usually Y up).
pub struct Mesh {
    pub positions: Vec<f64>, // x, y, z per vertex
    pub triangles: Vec<u32>, // three vertex indices per triangle
    pub normals: Vec<f64>,   // x, y, z per triangle corner, aligned with triangles
    pub colors: Vec<f32>,    // r, g, b per triangle; NaN without a material colour
}

// Floats per baked mesh triangle, matching MESH_TRIANGLE_STRIDE in lib.rs.
const TRIANGLE_FLOATS: usize = 21;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Flags {
    pub floor: bool,
    pub ceiling: bool,
    pub road: bool,
}

// One segment's part inside one cell, in tenths of a cell; what a slot of the cell stores.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub id: u32, // the segment it belongs to
    pub kind: SegmentKind,
    pub direction: Direction,
    pub offset: u64,    // across the segment, from the cell's low x/y edge
    pub thickness: u64, // size across the segment
    pub length: u64,    // size along the segment
    pub start: u64,     // along the segment, from the cell's low x/y edge
}

#[derive(Clone, Default)]
pub struct CellState {
    pub flags: Flags,
    pub pieces: SmallVec<[Piece; 3]>, // in the order they were added
}

#[derive(Default)]
pub struct CellSprites {
    pub sprites: Vec<Sprite>,
    pub ids: Vec<u32>, // aligned with sprites
}

// A model with its triangles in world space, ready to draw.
pub struct PlacedModel {
    pub model: Model,
    pub triangles: Vec<f32>,
    pub footprint: [f32; 4], // min x, min y, max x, max y
    pub top: f32,
    pub collision: Vec<CollisionBox>, // what blocks movement; empty when it does not collide
}

// Everything placed with an id.
pub enum Item {
    Segment { cells: SmallVec<[usize; 4]> }, // indexes of the cells holding its pieces
    Sprite { cell: Cell },
    Model(PlacedModel),
}

pub fn tenths(value: f64, name: &str) -> Result<i64, String> {
    let scaled = (value * 10.0).round();
    if (value * 10.0 - scaled).abs() > 1e-6 {
        return Err(format!("{name} {value} is not a multiple of 0.1"));
    }
    Ok(scaled as i64)
}

// Clips [start, start + size) in tenths to each cell it touches: cell, offset in the cell
// and size in the cell.
pub fn split_range(start: i64, size: i64) -> Vec<(i64, i64, i64)> {
    let mut pieces = Vec::new();
    let mut cell = start.div_euclid(10);
    while cell * 10 < start + size {
        let from = start.max(cell * 10);
        let to = (start + size).min(cell * 10 + 10);
        pieces.push((cell, from - cell * 10, to - from));
        cell += 1;
    }
    pieces
}

const SLOT_DOOR_BITS: [u64; 3] = [5, 4, 4];
const SLOT_DIRECTION_BITS: [u64; 3] = [6, 7, 8];
const SLOT_WINDOW_BITS: [u64; 2] = [9, 10];
const SEGMENT_COUNT_SHIFT: u64 = 12;
const SLOT_SHIFTS: [u64; 3] = [16, 32, 48];

// Packs a cell with its segments in slot order; see gridMap.ts for the layout.
fn encode_cell(flags: Flags, pieces: &[Piece]) -> Result<u64, &'static str> {
    if pieces.len() == 3
        && (pieces[1].kind == SegmentKind::Door) != (pieces[2].kind == SegmentKind::Door)
    {
        return Err("Segments 1 and 2 share one door bit; both or neither must be doors");
    }
    let mut value = 0u64;
    // Bit 0 marks cells with segments; the minimap colours them by it.
    if !pieces.is_empty() {
        value |= 1;
    }
    value |= (flags.floor as u64) << 1 | (flags.ceiling as u64) << 2 | (flags.road as u64) << 3;
    value |= (pieces.len() as u64) << SEGMENT_COUNT_SHIFT;
    for (slot, piece) in pieces.iter().enumerate() {
        match piece.kind {
            SegmentKind::Door => value |= 1 << SLOT_DOOR_BITS[slot],
            SegmentKind::Window => match SLOT_WINDOW_BITS.get(slot) {
                Some(bit) => value |= 1 << bit,
                None => return Err("Only segments 0 and 1 can be windows"),
            },
            SegmentKind::Wall => {}
        }
        if piece.direction == Direction::North {
            value |= 1 << SLOT_DIRECTION_BITS[slot];
        }
        let shift = SLOT_SHIFTS[slot];
        value |= piece.offset << shift
            | piece.thickness << (shift + 4)
            | piece.length << (shift + 8)
            | piece.start << (shift + 12);
    }
    Ok(value)
}

// Slot order matters for windows and the shared door bit, so try each order of the
// segments, in the order they were added first; the last error wins if none fits.
pub fn encode_any_order(flags: Flags, pieces: &[Piece]) -> Result<u64, &'static str> {
    let mut last_error = "a cell holds at most 3 segments";
    for order in permutations(pieces.len()) {
        let ordered: SmallVec<[Piece; 3]> = order.iter().map(|&i| pieces[i]).collect();
        match encode_cell(flags, &ordered) {
            Ok(value) => return Ok(value),
            Err(error) => last_error = error,
        }
    }
    Err(last_error)
}

// Every order of 0..count, each starting with its lowest remaining index first.
fn permutations(count: usize) -> Vec<Vec<usize>> {
    fn of(items: &[usize]) -> Vec<Vec<usize>> {
        if items.len() <= 1 {
            return vec![items.to_vec()];
        }
        (0..items.len())
            .flat_map(|i| {
                let mut rest = items.to_vec();
                let item = rest.remove(i);
                of(&rest).into_iter().map(move |mut order| {
                    order.insert(0, item);
                    order
                })
            })
            .collect()
    }
    of(&(0..count).collect::<Vec<_>>())
}

// Places a mesh in the world: OBJ files are Y up and the world is Z up with the ground on
// x/y. The footprint is centred on the model's x/y and its lowest point stands on z.
pub fn bake_model(mesh: &Mesh, model: Model) -> PlacedModel {
    let angle = model.angle * PI / 180.0;
    let (cos, sin) = (angle.cos(), angle.sin());
    // Swap the file's Y-up axes to the world's Z-up, then turn around the vertical axis.
    let to_world = |x: f64, y: f64, z: f64| [x * cos - z * sin, x * sin + z * cos, y];

    let world: Vec<[f64; 3]> = mesh
        .positions
        .chunks_exact(3)
        .map(|p| to_world(p[0], p[1], p[2]))
        .collect();
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for vertex in &world {
        for k in 0..3 {
            min[k] = min[k].min(vertex[k]);
            max[k] = max[k].max(vertex[k]);
        }
    }
    let scale = match model.height {
        Some(height) => height / (max[2] - min[2]),
        None => model.scale,
    };
    let shift = [
        model.x - ((min[0] + max[0]) / 2.0) * scale,
        model.y - ((min[1] + max[1]) / 2.0) * scale,
        model.z - min[2] * scale,
    ];

    let mut triangles = Vec::with_capacity(mesh.triangles.len() / 3 * TRIANGLE_FLOATS);
    for (t, corners) in mesh.triangles.chunks_exact(3).enumerate() {
        for (k, &vertex) in corners.iter().enumerate() {
            let corner = t * 3 + k;
            let v = world[vertex as usize];
            let n = &mesh.normals[corner * 3..corner * 3 + 3];
            let normal = to_world(n[0], n[1], n[2]);
            triangles.extend((0..3).map(|i| (v[i] * scale + shift[i]) as f32));
            triangles.extend(normal.map(|c| c as f32));
        }
        let color = &mesh.colors[t * 3..t * 3 + 3];
        if color[0].is_nan() {
            triangles.extend(model.color.map(|c| c as f32));
        } else {
            triangles.extend_from_slice(color);
        }
    }

    let half_width = ((max[0] - min[0]) / 2.0) * scale;
    let half_depth = ((max[1] - min[1]) / 2.0) * scale;
    let footprint = [
        (model.x - half_width) as f32,
        (model.y - half_depth) as f32,
        (model.x + half_width) as f32,
        (model.y + half_depth) as f32,
    ];
    let (bottom, top) = (model.z as f32, (model.z + (max[2] - min[2]) * scale) as f32);
    let collision = match model.collision {
        ModelCollision::None => Vec::new(),
        ModelCollision::Box => vec![CollisionBox {
            min_x: footprint[0],
            min_y: footprint[1],
            max_x: footprint[2],
            max_y: footprint[3],
            bottom,
            top,
        }],
        ModelCollision::Surface => surface_boxes(&triangles, footprint, bottom),
    };
    PlacedModel {
        model,
        triangles,
        footprint,
        top,
        collision,
    }
}

// Spacing of the samples a surface-collision model's top is measured at: the grid's precision,
// so stair treads, which are this deep, are sampled exactly.
pub const SURFACE_STEP: f32 = 0.1;

// Collision boxes under a model's top surface: over each SURFACE_STEP square of the world grid
// that the footprint touches, the highest point of the triangles above the square's centre,
// solid down to bottom. Neighbouring squares of the same height merge into one box, so a
// flight of stairs gets one box per step. Vertical triangles have no top and are skipped.
fn surface_boxes(triangles: &[f32], footprint: [f32; 4], bottom: f32) -> Vec<CollisionBox> {
    let squares = 1.0 / SURFACE_STEP;
    let (first_x, first_y) = (
        (footprint[0] * squares).floor() as i32,
        (footprint[1] * squares).floor() as i32,
    );
    let columns = ((footprint[2] * squares).ceil() as i32 - first_x).max(0) as usize;
    let rows = ((footprint[3] * squares).ceil() as i32 - first_y).max(0) as usize;
    // The highest top over each square's centre, row-major; -inf where nothing is above it.
    let mut tops = vec![f32::NEG_INFINITY; columns * rows];
    // The squares whose centres lie from low to high along one axis, as indexes from first.
    let span = |low: f32, high: f32, first: i32, count: usize| {
        let from = ((low * squares - 0.5).ceil() as i32 - first).max(0);
        let to = ((high * squares - 0.5).floor() as i32 - first).min(count as i32 - 1);
        from..=to
    };
    for t in triangles.chunks_exact(TRIANGLE_FLOATS) {
        let [a, b, c] = [0, 1, 2].map(|i| [t[i * 6], t[i * 6 + 1], t[i * 6 + 2]]);
        // Twice the triangle's area seen from above; zero for vertical triangles.
        let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        if area.abs() < 1e-9 {
            continue;
        }
        let (low_x, high_x) = (a[0].min(b[0]).min(c[0]), a[0].max(b[0]).max(c[0]));
        let (low_y, high_y) = (a[1].min(b[1]).min(c[1]), a[1].max(b[1]).max(c[1]));
        for row in span(low_y, high_y, first_y, rows) {
            let y = (first_y + row) as f32 / squares + SURFACE_STEP / 2.0;
            for column in span(low_x, high_x, first_x, columns) {
                let x = (first_x + column) as f32 / squares + SURFACE_STEP / 2.0;
                // Barycentric weights of the centre; all non-negative inside the triangle.
                let wa = ((b[0] - x) * (c[1] - y) - (b[1] - y) * (c[0] - x)) / area;
                let wb = ((c[0] - x) * (a[1] - y) - (c[1] - y) * (a[0] - x)) / area;
                let wc = 1.0 - wa - wb;
                if wa < -1e-4 || wb < -1e-4 || wc < -1e-4 {
                    continue;
                }
                let index = row as usize * columns + column as usize;
                tops[index] = tops[index].max(wa * a[2] + wb * b[2] + wc * c[2]);
            }
        }
    }

    // Runs of equal tops along each row, then runs of identical runs down the rows.
    let same = |a: f32, b: f32| (a - b).abs() < 1e-4;
    let mut boxes: Vec<CollisionBox> = Vec::new();
    // Boxes still growing down the rows: (first column, end column, top, index in boxes).
    let mut growing: Vec<(usize, usize, f32, usize)> = Vec::new();
    for row in 0..rows {
        let mut next = Vec::new();
        let mut column = 0;
        while column < columns {
            let top = tops[row * columns + column];
            let start = column;
            while column < columns && same(tops[row * columns + column], top) {
                column += 1;
            }
            if top <= bottom + 1e-4 {
                continue;
            }
            let edge = |square: usize, first: i32| (first + square as i32) as f32 / squares;
            let max_y = edge(row + 1, first_y);
            let extends = growing
                .iter()
                .find(|&&(from, to, height, _)| from == start && to == column && same(height, top));
            let index = match extends {
                Some(&(_, _, _, index)) => {
                    boxes[index].max_y = max_y;
                    index
                }
                None => {
                    boxes.push(CollisionBox {
                        min_x: edge(start, first_x),
                        min_y: edge(row, first_y),
                        max_x: edge(column, first_x),
                        max_y,
                        bottom,
                        top,
                    });
                    boxes.len() - 1
                }
            };
            next.push((start, column, top, index));
        }
        growing = next;
    }
    boxes
}

// A mesh from world-space quads (x, y, z with z up), each with its outward normal. Corners go
// round the quad's edge. Positions are written in the file axes bake_model expects (y up),
// so an unscaled, unrotated model of it centred on the quads' footprint stands where they are.
pub fn mesh_from_quads(quads: &[([[f64; 3]; 4], [f64; 3])]) -> Mesh {
    let to_file = |[x, y, z]: [f64; 3]| [x, z, y];
    let mut mesh = Mesh {
        positions: Vec::with_capacity(quads.len() * 12),
        triangles: Vec::with_capacity(quads.len() * 6),
        normals: Vec::with_capacity(quads.len() * 18),
        colors: vec![f32::NAN; quads.len() * 6], // two triangles per quad, from the model
    };
    for (corners, normal) in quads {
        let first = (mesh.positions.len() / 3) as u32;
        for corner in corners {
            mesh.positions.extend(to_file(*corner));
        }
        for corner in [0, 1, 2, 0, 2, 3] {
            mesh.triangles.push(first + corner);
            mesh.normals.extend(to_file(*normal));
        }
    }
    mesh
}

// The mesh of a flight of stairs over the footprint min to max (world x/y, in tenths of a
// cell), climbing towards up from height 0 to 1 in one step per tenth of its run: each step's
// tread, its riser above the step before, both sides down to 0, the back of the top step and
// the bottom. Faces inside the stairs are left out.
pub fn stairs_mesh(min: (i64, i64), max: (i64, i64), up: Compass) -> Mesh {
    let tenth = |value: i64| value as f64 / 10.0;
    let along_x = matches!(up, Compass::East | Compass::West);
    let steps = if along_x {
        max.0 - min.0
    } else {
        max.1 - min.1
    };
    let rise = 1.0 / steps as f64;
    // The side of a rectangle (min x, min y, max x, max y) facing a direction, with the corners
    // at its ends and that direction as a normal.
    let side = |[x0, y0, x1, y1]: [f64; 4], facing: Compass| match facing {
        Compass::North => ([x0, y0], [x1, y0], [0.0, -1.0, 0.0]),
        Compass::South => ([x1, y1], [x0, y1], [0.0, 1.0, 0.0]),
        Compass::West => ([x0, y1], [x0, y0], [-1.0, 0.0, 0.0]),
        Compass::East => ([x1, y0], [x1, y1], [1.0, 0.0, 0.0]),
    };
    let wall = |rect: [f64; 4], facing: Compass, low: f64, high: f64| {
        let ([ax, ay], [bx, by], normal) = side(rect, facing);
        (
            [[ax, ay, low], [bx, by, low], [bx, by, high], [ax, ay, high]],
            normal,
        )
    };
    let flat = |[x0, y0, x1, y1]: [f64; 4], z: f64, normal: [f64; 3]| {
        ([[x0, y0, z], [x1, y0, z], [x1, y1, z], [x0, y1, z]], normal)
    };
    let (down, sides) = match up {
        Compass::North => (Compass::South, [Compass::West, Compass::East]),
        Compass::South => (Compass::North, [Compass::West, Compass::East]),
        Compass::East => (Compass::West, [Compass::North, Compass::South]),
        Compass::West => (Compass::East, [Compass::North, Compass::South]),
    };

    let footprint = [tenth(min.0), tenth(min.1), tenth(max.0), tenth(max.1)];
    let mut quads = vec![flat(footprint, 0.0, [0.0, 0.0, -1.0])];
    for step in 0..steps {
        // The step's footprint: the tenth of the run step tenths up from the bottom.
        let rect = match up {
            Compass::East => [
                tenth(min.0 + step),
                footprint[1],
                tenth(min.0 + step + 1),
                footprint[3],
            ],
            Compass::West => [
                tenth(max.0 - step - 1),
                footprint[1],
                tenth(max.0 - step),
                footprint[3],
            ],
            Compass::South => [
                footprint[0],
                tenth(min.1 + step),
                footprint[2],
                tenth(min.1 + step + 1),
            ],
            Compass::North => [
                footprint[0],
                tenth(max.1 - step - 1),
                footprint[2],
                tenth(max.1 - step),
            ],
        };
        let (below, top) = (step as f64 * rise, (step + 1) as f64 * rise);
        quads.push(flat(rect, top, [0.0, 0.0, 1.0]));
        quads.push(wall(rect, down, below, top));
        for facing in sides {
            quads.push(wall(rect, facing, 0.0, top));
        }
        if step == steps - 1 {
            quads.push(wall(rect, up, 0.0, top));
        }
    }
    mesh_from_quads(&quads)
}
