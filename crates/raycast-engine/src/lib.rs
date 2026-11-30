use helpers::{
    get_bits, get_grid_value, has_bit_set, to_fixed, to_fixed_i64, BlockedHeights, Cell,
    ScreenTriangle, SpritePart, Texture, TranslationResult, FIXED_ONE, FIXED_SHIFT,
};
pub use helpers::{
    story_layer, Background, CollisionBox, CollisionCells, Player, Position, Sprite, Terrain,
    TextureData, TextureMap, TextureMetaMap, TextureType,
};
use smallvec::SmallVec;
pub use world::{World, PLANE_FOOTPRINT_BIT};
pub use world_helpers::{
    mesh_from_quads, Area, Compass, Direction, Mesh, Model, ModelCollision, Placement, Point,
    Segment, SegmentKind, SpritePlacement, Stairs, SURFACE_STEP,
};

use rayon::prelude::*;

mod helpers;
mod line_intersection;
mod world;
mod world_helpers;
use geo::{Coord, Distance, Euclidean, Line};
use line_intersection::LineInterval;
use std::f32::consts::PI;
use std::{collections::HashMap, f32::MAX};

// Draws one frame into img_slice (RGBA, width x height), column_depth (one per column) and
// depth (one per pixel), and stores each pass's duration in pass_times, timed with now_ms.
#[inline(never)]
pub fn render(
    position: &Position,
    world: &World, // grid, sprites and models
    img_slice: &mut [u8],
    column_depth: &mut [f32],
    // One per-pixel depth buffer, built up by the passes in order: the floor pass resets it
    // and stores floor, ceiling and roof depth; the mesh pass adds nearer mesh pixels; the
    // sprite pass then skips wall, window and sprite pixels behind either.
    depth: &mut [f32],
    pass_times: &mut [f32], // RENDER_PASS_COUNT milliseconds, one per pass in run order
    width: i32,
    height: i32,
    light_range: i32,
    range: i8,
    map_light: i32,
    background: &Background,
    sprites_texture_map: &TextureMap, // contains textures along with angled textures
    sprites_texture_meta_map: &TextureMetaMap,
    now_ms: impl Fn() -> f64, // a clock in milliseconds, used only for pass_times
) {
    let position = *position;

    let wall_texture_meta = sprites_texture_meta_map
        .get_map()
        .get(&(TextureType::WALL as i32))
        .unwrap();
    let wall_texture = sprites_texture_map
        .get_map()
        .get(&(TextureType::WALL as i32, 0))
        .unwrap();

    let ceiling_texture_meta = sprites_texture_meta_map
        .get_map()
        .get(&(TextureType::CEILING as i32))
        .unwrap();
    let ceiling_texture = sprites_texture_map
        .get_map()
        .get(&(TextureType::CEILING as i32, 0))
        .unwrap();

    let floor_texture_meta = sprites_texture_meta_map
        .get_map()
        .get(&(TextureType::FLOOR as i32))
        .unwrap();
    let floor_texture = sprites_texture_map
        .get_map()
        .get(&(TextureType::FLOOR as i32, 0))
        .unwrap();

    let road_texture_meta = sprites_texture_meta_map
        .get_map()
        .get(&(TextureType::ROAD as i32))
        .unwrap();
    let road_texture = sprites_texture_map
        .get_map()
        .get(&(TextureType::ROAD as i32, 0))
        .unwrap();

    let door_texture_meta = sprites_texture_meta_map
        .get_map()
        .get(&(TextureType::DOOR as i32))
        .unwrap();
    let door_texture = sprites_texture_map
        .get_map()
        .get(&(TextureType::DOOR as i32, 0))
        .unwrap();

    let roof_texture_meta = sprites_texture_meta_map
        .get_map()
        .get(&(TextureType::ROOF as i32))
        .unwrap();
    let roof_texture = sprites_texture_map
        .get_map()
        .get(&(TextureType::ROOF as i32, 0))
        .unwrap();

    // Filled by the wall raycast from the cells its rays reach: sprites (and window
    // glass) for the column-based sprite pass, model ids for the triangle mesh pass.
    let mut found_sprites: SmallVec<[Sprite; 1024]> = vec![].into();
    let mut found_models: Vec<u32> = Vec::new();

    let mut pass_start = now_ms();
    // Store the time since the previous mark as this pass's duration.
    let mut end_pass = |pass: usize| {
        let now = now_ms();
        pass_times[pass] = (now - pass_start) as f32;
        pass_start = now;
    };

    draw_background_image_prescaled(&position, background, img_slice, width, height);
    end_pass(0);
    draw_ceiling_floor_raycast(
        &position,
        img_slice,
        floor_texture,
        ceiling_texture,
        road_texture,
        width,
        height,
        light_range,
        map_light,
        floor_texture_meta.width,
        floor_texture_meta.height,
        ceiling_texture_meta.width,
        ceiling_texture_meta.height,
        road_texture_meta.width,
        road_texture_meta.height,
        world,
        roof_texture,
        roof_texture_meta.width,
        roof_texture_meta.height,
        depth,
    );
    end_pass(1);
    draw_walls_raycast(
        &position,
        column_depth,
        width,
        range,
        wall_texture_meta.width,
        world,
        &mut found_sprites,
        &mut found_models,
    );
    end_pass(2);
    // Only models in cells the rays reached are drawn, like sprites.
    let visible_meshes: Vec<&[f32]> = found_models
        .iter()
        .filter_map(|&model| world.model_triangles(model))
        .collect();
    // Meshes go first so walls, sprites and window glass in front of them draw over them.
    draw_meshes(
        &position,
        img_slice,
        width,
        height,
        &visible_meshes,
        depth,
        light_range,
        map_light,
    );
    end_pass(3);
    draw_sprites(
        &position,
        img_slice,
        width,
        height,
        column_depth,
        light_range,
        map_light,
        sprites_texture_map,
        sprites_texture_meta_map,
        &mut found_sprites,
        depth,
    );
    end_pass(4);
}

// Passes timed by render: sky, floors/ceilings/roofs, wall raycast, meshes, sprites.
pub const RENDER_PASS_COUNT: usize = 5;

// Casts one screen column's ray through every story at once. Returns the depth that hides
// everything behind it in the column (infinite when walls of some story can show past it),
// the column data, the cells holding sprites or models with the heights blocked from this
// column's view when the ray reached them, and the wall, door and window hits.
pub fn raycast_column(
    column: i32,
    position: &Position,
    world: &World, // every story's grid layer, and the cells holding sprites or models
    width: i32,
    range: i8,
    wall_texture_width: i32,
    skip_sprites_and_writes: bool,
    stop_at_window: bool,
) -> (
    f32,
    [i32; 7],
    Vec<(Cell, BlockedHeights)>,
    SmallVec<[Sprite; 4]>,
) {
    let (map_data, map_width, stories) = (world.grid(), world.size(), world.stories());
    // The eye's story's first wall or door hides the rest of that story; the ray continues
    // through the other stories to find walls visible over, under or beyond it. Above the top
    // story there is no eye's story.
    let eye_story = position.eye_story().filter(|&story| story < stories);
    let mut occupied_cells: Vec<(Cell, BlockedHeights)> = Vec::new();
    let mut segment_hits: SmallVec<[Sprite; 4]> = SmallVec::new();

    // x-coordinate in camera space
    let camera_x = (2.0 * (column as f32) / (width as f32)) - 1.0;

    let ray_dir_x = position.dir_x + position.plane_x * camera_x;
    let ray_dir_y = position.dir_y + position.plane_y * camera_x;

    let mut map_x = position.map_x;
    let mut map_y = position.map_y;

    // length of ray from one x or y-side to next x or y-side
    let delta_dist_x = ray_dir_x.abs().recip();
    let delta_dist_y = ray_dir_y.abs().recip();

    let mut perp_wall_dist = 0.0;

    // what direction to step in x or y-direction (either +1 or -1)
    let step_x: i8;
    let step_y: i8;
    let mut side = 0;

    let mut side_dist_x: f32 = 0.0;
    let mut side_dist_y: f32 = 0.0;

    // initial side dists;
    // starting from the player, we find the nearest horizontal (stepX) and vertical (stepY) gridlines
    if ray_dir_x < 0.0 {
        step_x = -1;
        side_dist_x += (position.x - map_x as f32) * delta_dist_x;
    } else {
        step_x = 1;
        side_dist_x += (map_x as f32 + 1.0 - position.x) * delta_dist_x;
    }

    if ray_dir_y < 0.0 {
        step_y = -1;
        side_dist_y += (position.y - map_y as f32) * delta_dist_y;
    } else {
        step_y = 1;
        side_dist_y += (map_y as f32 + 1.0 - position.y) * delta_dist_y;
    }

    // Set when a wall or door of the eye's story ends that story's part of the ray.
    let mut hit = false;
    let mut hit_type: i8 = 1;
    let mut remaining_range: i8 = range;
    let initial_bit_offset = 16;
    // Stories the ray still looks for walls in. A story is done at the first wall or door that
    // hides the rest of it: in the eye's story, any. In another story, one no nearer than
    // where the next story towards the eye was done, so that story's walls cover the gap
    // above or below it. Each cell takes the eye's story first, then outwards from it.
    let mut open: SmallVec<[bool; 8]> = SmallVec::from_elem(true, stories);
    let mut open_stories = stories;
    let order: SmallVec<[usize; 8]> = match eye_story {
        Some(eye) => (eye..stories).chain((0..eye).rev()).collect(),
        None => (0..stories).rev().collect(),
    };
    // Euclidean distance of the wall that finished each story.
    let mut done_at: SmallVec<[f32; 8]> = SmallVec::from_elem(f32::INFINITY, stories);
    // Whether every cell so far has a slab over and under the eye's story. Behind a wall of
    // the eye's story, such slabs hide the stories above and below it.
    let mut covered_above = true;
    let mut covered_below = true;
    // Whether the stories above or below the eye's were finished by those slabs.
    let mut slab_above = false;
    let mut slab_below = false;
    // Perpendicular distance to the farthest wall that finished a story.
    let mut finished_depth: f32 = 0.0;
    // Whether each plane from 1 up has a slab over the previous cell, to find slab edges.
    let mut previous_slabs: Option<SmallVec<[bool; 8]>> = None;
    let story_value = |x: i32, y: i32, story: i32| {
        get_grid_value(
            x,
            y,
            map_width as i32,
            story_layer(map_data, map_width, story),
        )
    };

    let position_coord = Coord::from([position.x, position.y]);
    // Ray parameter for a thousandth of a world unit back towards the eye.
    let step_back = 0.001 / (ray_dir_x * ray_dir_x + ray_dir_y * ray_dir_y).sqrt();

    // local pre-initialized while/for loop variables
    let mut bit_width = 0;
    let mut local_width: f32 = 1.0;
    let mut local_offset: f32 = 1.0;
    let mut bit_offset = 0;
    let mut bit_thickness = 0;
    let mut bit_offset_secondary = 0;
    let mut is_door = false;
    let mut is_window = false;
    let mut is_east = false;
    let mut local_distance_multiplier = 0.0;
    let mut local_side = 0;
    let mut local_intersection_coord: Coord<f32> = Coord::zero();
    // from east or west side
    // offset is defined from the east or north
    let mut offset: f32;
    let mut distance_offset: f32;
    let mut ray_dirs: [f32; 2];
    let mut sides: [i32; 2];
    let mut new_map_start_x;
    let mut new_map_end_x;
    let mut new_map_start_y;
    let mut new_map_end_y;
    let mut segment_map_adder;

    // ray between player position and point on the ray direction
    let line = LineInterval::ray(Line {
        start: (position.x, position.y).into(),
        end: (position.x + ray_dir_x, position.y + ray_dir_y).into(),
    });

    while open_stories > 0 && remaining_range >= 0 {
        // This cell in every story, ground first, and whether each plane from 1 up has a slab.
        let values: SmallVec<[u64; 8]> = (0..stories)
            .map(|story| story_value(map_x, map_y, story as i32))
            .collect();
        let slabs: SmallVec<[bool; 8]> = (1..=stories)
            .map(|plane| slab_at(values[plane - 1], values.get(plane).copied().unwrap_or(0)))
            .collect();
        // The heights (z) at which the walls and slabs this ray has already passed block its
        // view of this cell and everything farther: once the eye's story is done, the run of
        // finished stories around it, or everything a slab finished.
        let blocked = match eye_story.filter(|_| hit) {
            None => BlockedHeights::NONE,
            Some(eye) => {
                let mut low = eye;
                while low > 0 && !open[low - 1] {
                    low -= 1;
                }
                let mut high = eye + 1;
                while high < stories && !open[high] {
                    high += 1;
                }
                BlockedHeights {
                    bottom: if slab_below {
                        f32::NEG_INFINITY
                    } else {
                        low as f32
                    },
                    top: if slab_above {
                        f32::INFINITY
                    } else {
                        high as f32
                    },
                }
            }
        };
        if let Some(eye) = eye_story.filter(|_| !hit) {
            if eye + 1 < stories {
                covered_above &= slabs[eye];
            }
            if eye > 0 {
                covered_below &= slabs[eye - 1];
            }
        }
        // While every cell so far has a slab over the eye's story, the stories above it are out
        // of sight; likewise below.
        let (above, below) = (covered_above, covered_below);
        let out_of_sight = move |story: usize, hit: bool| {
            eye_story.is_some_and(|eye| !hit && ((story > eye && above) || (story < eye && below)))
        };

        // Entering a cell whose slab the last cell lacked, the ray meets the slab's edge: a face
        // one slab thick on the cell's side, at the top of the story below the plane.
        let mut edges: SmallVec<[(usize, Sprite); 2]> = SmallVec::new();
        if let Some(previous) = previous_slabs
            .as_ref()
            .filter(|previous| !skip_sprites_and_writes && **previous != slabs)
        {
            for plane in 1..=stories {
                let story = plane - 1;
                if !slabs[story] || previous[story] || !open[story] || out_of_sight(story, hit) {
                    continue;
                }
                let along = if side == 0 {
                    side_dist_x - delta_dist_x
                } else {
                    side_dist_y - delta_dist_y
                };
                let (x, y) = (
                    position.x + ray_dir_x * along,
                    position.y + ray_dir_y * along,
                );
                let edge = Sprite {
                    x,
                    y,
                    angle: 0,
                    height: (SLAB_THICKNESS * 100.0).round() as i32,
                    r#type: TextureType::ROOF as i32,
                    column: column as u32,
                    distance: Euclidean.distance(Coord::from([x, y]), position_coord),
                    distance_fixed: 0,
                    dx: 0.,
                    dy: 0.,
                    fract: if side == 0 { y.fract() } else { x.fract() },
                    z: plane as f32 - SLAB_THICKNESS,
                };
                edges.push((story, edge));
            }
        }

        // The nearest wall or door of each story in this cell, kept only when it has slab edges.
        let mut nearest_wall: Option<SmallVec<[f32; 8]>> =
            (!edges.is_empty()).then(|| SmallVec::from_elem(MAX, stories));

        for &story in &order {
            if !open[story] || out_of_sight(story, hit) {
                continue;
            }
            let value: u64 = values[story];
            // Outside the eye's story, walls show over or under nearer ones, so keep going.
            let see_past_walls = eye_story != Some(story);
            let mut story_hit = false;
            let mut distance_multiplier = 0.0; // how much to move back/forward the distance due to internal offsets
            let mut distance = MAX;
            let num_walls = get_bits(value, 12);

            // if wall bit is set
            if num_walls > 0 {
                hit_type = 1 as i8;

                // we support up to three lines per coordinate
                for i in 0..num_walls {
                    match i {
                        0 => {
                            bit_width = get_bits(value, initial_bit_offset + 8);
                            bit_offset = get_bits(value, initial_bit_offset);
                            bit_thickness = get_bits(value, initial_bit_offset + 4);
                            bit_offset_secondary = get_bits(value, initial_bit_offset + 12);
                            is_door = has_bit_set(value, 5);
                            is_east = !has_bit_set(value, 6);
                            is_window = has_bit_set(value, 9);
                        }
                        1 => {
                            bit_width = get_bits(value, initial_bit_offset + 24);
                            bit_offset = get_bits(value, initial_bit_offset + 16);
                            bit_thickness = get_bits(value, initial_bit_offset + 20);
                            bit_offset_secondary = get_bits(value, initial_bit_offset + 28);
                            is_door = has_bit_set(value, 4);
                            is_east = !has_bit_set(value, 7);
                            is_window = has_bit_set(value, 10);
                        }
                        2 => {
                            bit_width = get_bits(value, initial_bit_offset + 40);
                            bit_offset = get_bits(value, initial_bit_offset + 32);
                            bit_thickness = get_bits(value, initial_bit_offset + 36);
                            bit_offset_secondary = get_bits(value, initial_bit_offset + 44);
                            is_door = has_bit_set(value, 4);
                            is_east = !has_bit_set(value, 8);
                            is_window = false;
                        }
                        _ => (),
                    };

                    let offset1: f32 = (bit_offset % 11) as f32 / 10.0;
                    let thickness: f32 = (bit_thickness % 11) as f32 / 10.0;
                    let offset_secondary: f32 = (bit_offset_secondary % 11) as f32 / 10.0;
                    let depth: f32 = (bit_width % 11) as f32 / 10.0;

                    if is_east {
                        ray_dirs = [ray_dir_x, ray_dir_y];
                        sides = [0, 1];
                    } else {
                        ray_dirs = [ray_dir_y, ray_dir_x];
                        sides = [1, 0];
                    }

                    if ray_dirs[0] <= 0.0 {
                        offset = offset1 + thickness;
                        // from east side
                        distance_offset = offset;
                    } else {
                        offset = offset1;
                        distance_offset = 1.0 - offset;
                    }

                    // find the intersection of a line segment and an infinite line
                    if is_east {
                        new_map_start_x = map_x as f32 + offset;
                        new_map_end_x = new_map_start_x;
                        new_map_start_y = map_y as f32 + offset_secondary;
                        new_map_end_y = new_map_start_y + depth;
                    } else {
                        new_map_start_y = map_y as f32 + offset;
                        new_map_end_y = new_map_start_y;
                        new_map_start_x = map_x as f32 + offset_secondary;
                        new_map_end_x = new_map_start_x + depth;
                    }

                    // the segment of line at the offset of the wall
                    let segment = LineInterval::line_segment(Line {
                        start: (new_map_start_x, new_map_start_y).into(),
                        end: (new_map_end_x, new_map_end_y).into(),
                    });

                    // check main segment line
                    let intersection = segment.relate(&line).unique_intersection();

                    let mut local_hit = false;
                    if let Some(coord) = intersection {
                        local_intersection_coord = coord;
                        local_hit = true;

                        // move it back for the amount it should move back (assign to both even though only 1 will be used, x for east/west and y for north/south)
                        local_distance_multiplier = 1.0 - (distance_offset);

                        local_side = sides[0];

                        // since we'd like texture to match the width if it's a door
                        if is_door || is_window {
                            local_width = depth;
                            local_offset = offset_secondary;
                        } else {
                            local_width = 1.0;
                            local_offset = 0.0;
                        }
                    } else {
                        // the segment of line between the offsets of the wall
                        if ray_dirs[1] > 0.0 {
                            // depending on which side we're looking at the space between the offsets from
                            segment_map_adder = offset_secondary;
                        } else {
                            segment_map_adder = offset_secondary + depth;
                        }

                        if is_east {
                            new_map_start_x = map_x as f32 + offset1;
                            new_map_end_x = new_map_start_x + thickness;
                            new_map_start_y = map_y as f32 + segment_map_adder;
                            new_map_end_y = new_map_start_y;
                        } else {
                            new_map_start_x = map_x as f32 + segment_map_adder;
                            new_map_end_x = new_map_start_x;
                            new_map_start_y = map_y as f32 + offset1;
                            new_map_end_y = new_map_start_y + thickness;
                        }

                        // the segment of line between the offsets of the wall
                        let segment_between = LineInterval::line_segment(Line {
                            start: (new_map_start_x, new_map_start_y).into(),
                            end: (new_map_end_x, new_map_end_y).into(),
                        });

                        // check line between segments of thickness
                        let intersection_between =
                            segment_between.relate(&line).unique_intersection();
                        if let Some(coord) = intersection_between {
                            local_intersection_coord = coord;
                            local_hit = true;
                            local_side = sides[1];
                            hit_type = 1; // show wall even if door since this is the side

                            // no texture x snehaningans from the sides
                            local_width = 1.0;
                            local_offset = 0.0;

                            if ray_dirs[1] < 0.0 {
                                // move it back for the amount it should move back due to depth
                                // && move it forward for the amount it should move forward due to secondary offset
                                // if we're looking at it from the shortened side
                                local_distance_multiplier = 1.0 - depth - offset_secondary;
                            } else {
                                // move it back for the amount it should move back due to secondary offset
                                local_distance_multiplier = offset_secondary;
                            }
                        }
                    }
                    if local_hit {
                        // take the shortest of the two paths
                        let local_distance =
                            Euclidean.distance(local_intersection_coord, position_coord);
                        // Outside the eye's story, farther segments in this cell can still be visible.
                        if local_distance < distance || see_past_walls {
                            // we'll only use this data if we're stopping at a window or it's not a window
                            if (!is_window || stop_at_window) && local_distance < distance {
                                distance = local_distance;
                                side = local_side;
                                story_hit = true;
                                distance_multiplier = local_distance_multiplier;
                            }
                            // switch which side we were raycasting from to take the fract part to know where the texture was hit
                            let mut fract: f32;
                            if local_side == 1 {
                                fract = local_intersection_coord.x.fract();
                            } else {
                                fract = local_intersection_coord.y.fract();
                            }

                            let texture_type;

                            // has door bit set
                            if is_door {
                                hit_type = 0x2 as i8;
                                texture_type = TextureType::DOOR as i32;
                                // since we'd like the texture to match the width
                                fract -= local_offset;
                                fract /= local_width;
                            } else if is_window {
                                hit_type = 0x3 as i8;
                                texture_type = TextureType::WINDOW as i32;
                                // since we'd like the texture to match the width
                                fract -= local_offset;
                                fract /= local_width;
                            } else {
                                hit_type = 1;
                                texture_type = TextureType::WALL as i32;
                            }

                            // add to visible sprites
                            if !skip_sprites_and_writes {
                                let slab_in = |cell: (i32, i32)| {
                                    if cell == (map_x, map_y) {
                                        slabs[story]
                                    } else {
                                        slab_at(
                                            story_value(cell.0, cell.1, story as i32),
                                            story_value(cell.0, cell.1, story as i32 + 1),
                                        )
                                    }
                                };
                                // Whether a slab touches the wall: over its own cell, or over
                                // any cell it borders, across its thickness or at its ends.
                                let (across, along) = (
                                    [offset1, offset1 + thickness],
                                    [offset_secondary, offset_secondary + depth],
                                );
                                let ([x0, x1], [y0, y1]) = if is_east {
                                    (across, along)
                                } else {
                                    (along, across)
                                };
                                let touches_slab = slab_in((map_x, map_y))
                                    || (x0 <= 0.001 && slab_in((map_x - 1, map_y)))
                                    || (x1 >= 0.999 && slab_in((map_x + 1, map_y)))
                                    || (y0 <= 0.001 && slab_in((map_x, map_y - 1)))
                                    || (y1 >= 0.999 && slab_in((map_x, map_y + 1)));
                                let wall = Sprite {
                                    x: local_intersection_coord.x,
                                    y: local_intersection_coord.y,
                                    angle: 0,
                                    // Every wall, door and window ends one slab thickness under
                                    // its story's top.
                                    height: WALL_HEIGHT_PERCENT,
                                    r#type: texture_type as i32,
                                    column: column as u32,
                                    distance: local_distance,
                                    distance_fixed: 0,
                                    dx: 0.,
                                    dy: 0.,
                                    fract,
                                    z: story as f32,
                                };
                                // Seen from open air, a slab touching the wall shows its edge
                                // above it as a band.
                                let front = (
                                    (local_intersection_coord.x - ray_dir_x * step_back).floor()
                                        as i32,
                                    (local_intersection_coord.y - ray_dir_y * step_back).floor()
                                        as i32,
                                );
                                if touches_slab && !slab_in(front) {
                                    segment_hits.push(Sprite {
                                        height: (SLAB_THICKNESS * 100.0).round() as i32,
                                        r#type: TextureType::ROOF as i32,
                                        z: story as f32 + 1.0 - SLAB_THICKNESS,
                                        ..wall.clone()
                                    });
                                }
                                segment_hits.push(wall);
                            }
                        }
                    }
                }
            }

            // handle thick wall
            if value == 1 {
                story_hit = true;
            }
            if let Some(nearest_wall) = nearest_wall.as_mut() {
                nearest_wall[story] = if value == 1 { 0.0 } else { distance };
            }

            // The next story towards the eye; above every story, the one above this one.
            let inner = match eye_story {
                Some(eye) if story > eye => Some(story - 1),
                Some(eye) if story < eye => Some(story + 1),
                Some(_) => None,
                None => Some(story + 1).filter(|&above| above < stories),
            };
            let finishes = story_hit
                && (!see_past_walls
                    || inner.is_some_and(|inner| !open[inner] && done_at[inner] <= distance));
            if finishes {
                // The distance to this wall, moved back or forward by the slot's offset in the cell.
                let (side_dist, delta_dist) = if side == 0 {
                    (side_dist_x, delta_dist_x)
                } else {
                    (side_dist_y, delta_dist_y)
                };
                finished_depth = finished_depth.max(
                    (side_dist + delta_dist * distance_multiplier - delta_dist)
                        * position.plane_length,
                );
                open[story] = false;
                open_stories -= 1;
                done_at[story] = distance;
            }
            if finishes && !see_past_walls {
                hit = true;
                // Slabs all the way to this wall hide the stories past it above or below.
                slab_above = covered_above && story + 1 < stories;
                slab_below = covered_below && story > 0;
                for other in 0..stories {
                    let hidden =
                        (other > story && covered_above) || (other < story && covered_below);
                    if open[other] && hidden {
                        open[other] = false;
                        open_stories -= 1;
                        done_at[other] = 0.0;
                    }
                }
            }
        }

        // A wall or door of the same story flush with a slab edge, or in front of it, hides it.
        if let Some(nearest_wall) = nearest_wall {
            segment_hits.extend(
                edges
                    .into_iter()
                    .filter(|(story, edge)| edge.distance < nearest_wall[*story] - 0.001)
                    .map(|(_, edge)| edge),
            );
        }
        previous_slabs = Some(slabs);

        // only add coord if sprites or models exist in it;
        // TODO: check more smartly
        if !skip_sprites_and_writes && column % 5 == 0 {
            if world.occupied(&(map_x, map_y)) {
                let _ = occupied_cells.push(((map_x, map_y), blocked));
            }
        }

        // don't do any more coordinate increments once no story is left to look in
        if open_stories == 0 {
            break;
        }

        // jump to next map square, either in x-direction, or in y-direction;
        // post-increment so we don't miss out on content in the immediate coordinate we're standing in
        if side_dist_x < side_dist_y {
            side_dist_x += delta_dist_x;
            map_x += step_x as i32;
            side = 0;
        } else {
            side_dist_y += delta_dist_y;
            map_y += step_y as i32;
            side = 1;
        }

        remaining_range -= 1;
    }

    // Calculate distance of perpendicular ray (Euclidean distance would give fisheye effect!)
    if side == 0 {
        perp_wall_dist += side_dist_x - delta_dist_x;
    } else {
        perp_wall_dist += side_dist_y - delta_dist_y;
    }

    perp_wall_dist = perp_wall_dist * position.plane_length;
    if open_stories == 0 {
        // Past the farthest finishing wall, every story is hidden.
        perp_wall_dist = finished_depth;
    } else if hit {
        // Walls of other stories can still show past the eye's story's wall.
        perp_wall_dist = f32::INFINITY;
    } else if eye_story.is_none() {
        // Above every story, per-pixel roof depth replaces whole-column wall occlusion.
        perp_wall_dist = f32::INFINITY;
    }

    let col_data = [0, column, 0, 0, 0, hit as i32, hit_type as i32];

    (
        perp_wall_dist,
        col_data,
        occupied_cells.to_vec(),
        segment_hits,
    )
}

#[inline(never)]
pub fn draw_walls_raycast(
    position: &Position,
    column_depth: &mut [f32],
    width: i32,
    range: i8,
    wall_texture_width: i32,
    world: &World, // grid, sprites and models
    found_sprites: &mut SmallVec<[Sprite; 1024]>,
    found_models: &mut Vec<u32>, // models in cells the rays reached, each listed once
) {
    let data: Vec<(
        f32,
        [i32; 7],
        Vec<(Cell, BlockedHeights)>,
        SmallVec<[Sprite; 4]>,
    )> = (0..width)
        .into_par_iter()
        .map(|column| {
            let (perp_wall_dist, col_data, occupied_cells, segment_hits) = raycast_column(
                column,
                position,
                world,
                width,
                range,
                wall_texture_width,
                false,
                false,
            );

            (perp_wall_dist, col_data, occupied_cells, segment_hits)
        })
        .collect();

    // Each reached cell with the heights (z) blocked along every ray that reached it: a height
    // stays blocked only if it is blocked along all of them.
    let mut reached_cells: HashMap<Cell, BlockedHeights> = HashMap::new();
    for (_, _, occupied_cells, _) in &data {
        for &(cell, blocked) in occupied_cells {
            let all = reached_cells.entry(cell).or_insert(BlockedHeights::ALL);
            all.bottom = all.bottom.max(blocked.bottom);
            all.top = all.top.min(blocked.top);
        }
    }

    for (cell, blocked) in &reached_cells {
        // Only what reaches out of the blocked heights can show.
        let shows = |bottom: f32, top: f32| bottom < blocked.bottom || top > blocked.top;
        found_sprites.extend(
            world
                .sprites_at(cell)
                .iter()
                .filter(|sprite| shows(sprite.z, sprite.z + sprite.height as f32 / 100.0))
                .cloned(),
        );
        found_models.extend(world.models_at(cell).iter().filter(|&&model| {
            world
                .model_heights(model)
                .is_some_and(|(bottom, top)| shows(bottom, top))
        }));
    }
    // A model covering several reached cells is drawn once.
    found_models.sort_unstable();
    found_models.dedup();
    // since sprites don't have a distance yet, do it now
    found_sprites.iter_mut().for_each(|sprite| {
        let local_distance = Euclidean.distance(
            Coord::from([position.x, position.y]),
            Coord::from([sprite.x, sprite.y]),
        );
        sprite.distance = local_distance;
    });

    for (idx, (perp_wall_dist, _, _, segment_hits)) in data.iter().enumerate() {
        column_depth[idx] = *perp_wall_dist;
        found_sprites.extend((*segment_hits).clone());
    }
}

// Check the shared wall-bottom/top footprint using cell-local coordinates.
// A cell's wall, door and window slots as local rectangles: min x, min y, max x, max y in
// cell units, and whether the slot is a door. A cell whose value is exactly 1 is one
// full-cell wall.
fn wall_slots(value: u64) -> SmallVec<[([f32; 4], bool); 3]> {
    if value == 1 {
        return SmallVec::from_slice(&[([0.0, 0.0, 1.0, 1.0], false)]);
    }
    (0..get_bits(value, 12).min(3))
        .map(|index| {
            // Each wall footprint uses four 4-bit fields, measured in tenths of a cell.
            let shift = 16 + index * 16;
            let primary = (get_bits(value, shift) % 11) as f32 / 10.0;
            let thickness = (get_bits(value, shift + 4) % 11) as f32 / 10.0;
            let length = (get_bits(value, shift + 8) % 11) as f32 / 10.0;
            let secondary = (get_bits(value, shift + 12) % 11) as f32 / 10.0;
            let door = has_bit_set(value, if index == 0 { 5 } else { 4 });
            // These are the existing orientation bits for the cell's three wall slots.
            let rect = if has_bit_set(value, [6, 7, 8][index as usize]) {
                [secondary, primary, secondary + length, primary + thickness]
            } else {
                [primary, secondary, primary + thickness, secondary + length]
            };
            (rect, door)
        })
        .collect()
}

fn inside_wall_footprint(value: u64, x: f32, y: f32) -> bool {
    // Coordinates are local to this cell.
    wall_slots(value)
        .iter()
        .any(|(r, _)| x >= r[0] && x < r[2] && y >= r[1] && y < r[3])
}

// Whether the slab between two stacked stories covers the whole cell, given the cell's value
// in the story below and in the story above: the lower story's ceiling bit 2, or the upper
// story's floor bit 1 or road bit 3.
fn slab_at(below: u64, above: u64) -> bool {
    has_bit_set(below, 2) || has_bit_set(above, 1) || has_bit_set(above, 3)
}

// Slabs are one thin wall thick. The slab at plane k fills the top of the story below it,
// from k - SLAB_THICKNESS up to k, so floors and roof tops stay at whole heights.
pub const SLAB_THICKNESS: f32 = 0.1;
// How far the eyes sit above the feet: a 1.65 m eye height where a world unit is 3 m, so a
// story's 0.9 ceiling is 2.7 m. The renderers and movement all use it.
pub const EYE_HEIGHT: f32 = 0.55;

impl Position {
    // Height of the eyes in world units.
    pub fn eye(&self) -> f32 {
        self.z + EYE_HEIGHT
    }

    // The story the eyes are in, whose walls hide the rest of it; None while the eyes are above
    // that story's walls' tops, where its walls hide nothing behind them.
    pub fn eye_story(&self) -> Option<usize> {
        let eye = self.eye();
        let story = eye.floor().max(0.0);
        (eye - story < 1.0 - SLAB_THICKNESS).then_some(story as usize)
    }
}

// Walls, doors and windows all stop one slab thickness under their story's top, slab or not:
// 0.9 of a story, as a sprite height in percent of one story.
const WALL_HEIGHT_PERCENT: i32 = 90;

#[inline(never)]
pub fn draw_ceiling_floor_raycast(
    position: &Position,
    img_slice: &mut [u8],
    floor_texture_array: &[u8],
    ceiling_texture_array: &[u8],
    road_texture_array: &[u8],
    width: i32,
    height: i32,
    light_range: i32,
    map_light: i32,
    floor_texture_width: i32,
    floor_texture_height: i32,
    ceiling_texture_width: i32,
    ceiling_texture_height: i32,
    road_texture_width: i32,
    road_texture_height: i32,
    world: &World,             // every story's layer of the grid
    roof_texture_array: &[u8], // Concrete pixels for roofs, wall tops and bare slab undersides.
    roof_texture_width: i32,
    roof_texture_height: i32,
    depth: &mut [f32], // Nearest horizontal surface per screen pixel.
) {
    let ray_dir_x0 = position.dir_x - position.plane_x;
    let ray_dir_y0 = position.dir_y - position.plane_y;
    let ray_dir_x1 = position.dir_x + position.plane_x;
    let ray_dir_y1 = position.dir_y + position.plane_y;
    let ray_dir_x_dist = ray_dir_x1 - ray_dir_x0;
    let ray_dir_y_dist = ray_dir_y1 - ray_dir_y0;
    let (map_data, map_width, stories) = (world.grid(), world.size(), world.stories());
    let (plane_masks, planes_used) = (world.plane_masks(), world.planes_used());
    let eye = position.eye();
    let middle_view_y = height as f32 * 0.5 + position.pitch as f32;

    let road_texture_data = Texture {
        data: road_texture_array,
        width: road_texture_width,
        height: road_texture_height,
    };
    let ceiling_texture_data = Texture {
        data: ceiling_texture_array,
        width: ceiling_texture_width,
        height: ceiling_texture_height,
    };
    let floor_texture_data = Texture {
        data: floor_texture_array,
        width: floor_texture_width,
        height: floor_texture_height,
    };
    let roof_texture_data = Texture {
        data: roof_texture_array,
        width: roof_texture_width,
        height: roof_texture_height,
    };

    img_slice
        .par_chunks_mut(width as usize * 4)
        .zip(depth.par_chunks_mut(width as usize))
        .enumerate()
        .for_each(|(y, (row, zrow))| {
            // Start each frame with no horizontal surface hiding this row.
            zrow.fill(f32::INFINITY);
            // Sample pixel centers relative to the pitched horizon.
            let p = y as f32 + 0.5 - middle_view_y;
            // Pixels of this row that a plane has drawn; nearer planes go first, so once every
            // pixel is drawn the farther planes would draw nothing.
            let mut drawn = 0;
            // Plane h is the floor of story h and the ceiling of story h - 1; the ground is 0.
            // Below the horizon only planes under the eye show, nearest first going down;
            // above it only planes over the eye, nearest first going up. Looking down, each
            // plane shows its slab's top and then, one slab thickness lower, the tops of walls
            // no slab covers; looking up, its slab's underside. The ground has only its top.
            let looking_down = p > 0.0;
            for index in 0..2 * (stories + 1) {
                if drawn == width as usize {
                    break;
                }
                let plane = if looking_down {
                    stories - index / 2
                } else {
                    index / 2
                };
                let is_ground = plane == 0;
                let second = index % 2 == 1;
                if (is_ground && (second || !looking_down)) || (second && !looking_down) {
                    continue;
                }
                let wall_tops = looking_down && second;
                let surface_height = if looking_down && !wall_tops {
                    plane as f32
                } else {
                    plane as f32 - SLAB_THICKNESS
                };
                let is_floor = eye > surface_height;
                // The surface faces away from the eye, or the eye is inside the slab.
                if is_floor != looking_down {
                    continue;
                }
                // The plane mask bits of cells where this surface can draw anything: the ground's
                // floor, road or wall bottoms; a slab's top or underside; or bare wall tops.
                let surface_bits: u64 = if is_ground {
                    1 | 1 << PLANE_FOOTPRINT_BIT
                } else if wall_tops {
                    1 << (PLANE_FOOTPRINT_BIT as usize + plane)
                } else {
                    1 << plane
                };
                // Nothing anywhere has this surface.
                if planes_used & surface_bits == 0 {
                    continue;
                }
                let below = story_layer(map_data, map_width, plane as i32 - 1);
                let above = story_layer(map_data, map_width, plane as i32);
                // A flat surface has the same forward depth across an entire screen row.
                let distance = (eye - surface_height) * width as f32 * 0.5 / p;
                let row_distance = distance / position.plane_length;
                // Skip the horizon and intersections behind or too close to the camera.
                if !distance.is_finite() || row_distance <= 0.02 {
                    continue;
                }
                let alpha = ((1.0 - distance / light_range as f32 + map_light as f32)
                    .clamp(0.0, 1.0)
                    * 256.0) as u16;
                // Wide fixed coordinates avoid overflow near the horizon on large views.
                let floor_step_x = to_fixed_i64(row_distance * ray_dir_x_dist / width as f32);
                let floor_step_y = to_fixed_i64(row_distance * ray_dir_y_dist / width as f32);
                let base_x = to_fixed_i64(
                    position.x + row_distance * (ray_dir_x0 + position.plane_x / width as f32),
                );
                let base_y = to_fixed_i64(
                    position.y + row_distance * (ray_dir_y0 + position.plane_y / width as f32),
                );
                let mut world_x = base_x;
                let mut world_y = base_y;

                for (pixel, z) in row.chunks_exact_mut(4).zip(zrow.iter_mut()) {
                    // A nearer plane may already cover this pixel.
                    if distance < *z {
                        let map_x = (world_x >> FIXED_SHIFT) as i32;
                        let map_y = (world_y >> FIXED_SHIFT) as i32;
                        // Nothing of this surface in this cell: one read instead of two.
                        let mask = get_grid_value(map_x, map_y, map_width as i32, plane_masks);
                        if mask & surface_bits == 0 {
                            world_x += floor_step_x;
                            world_y += floor_step_y;
                            continue;
                        }
                        // The cell in the story above the plane and in the story below it.
                        let value = get_grid_value(map_x, map_y, map_width as i32, above);
                        let below_value = if is_ground {
                            0
                        } else {
                            get_grid_value(map_x, map_y, map_width as i32, below)
                        };
                        let has_floor = has_bit_set(value, 1);
                        let has_road = has_bit_set(value, 3);
                        let has_ceiling = has_bit_set(below_value, 2);
                        // Wall bottoms and tops share one footprint; full-cell surfaces need no check.
                        let on_wall = |value: u64| {
                            inside_wall_footprint(
                                value,
                                (world_x & (FIXED_ONE as i64 - 1)) as f32 / FIXED_ONE as f32,
                                (world_y & (FIXED_ONE as i64 - 1)) as f32 / FIXED_ONE as f32,
                            )
                        };
                        let tex = if wall_tops {
                            // The top of a wall below the plane, where no slab covers it.
                            (!has_ceiling && !has_floor && !has_road && on_wall(below_value))
                                .then_some(&roof_texture_data)
                        } else if is_floor {
                            // Seen from above: the upper story's floor, else the lower story's
                            // roof.
                            if has_road {
                                Some(&road_texture_data)
                            } else if has_floor {
                                Some(&floor_texture_data)
                            } else if is_ground {
                                on_wall(value).then_some(&floor_texture_data)
                            } else if has_ceiling {
                                Some(&roof_texture_data)
                            } else {
                                None
                            }
                        } else if has_ceiling {
                            Some(&ceiling_texture_data)
                        } else if has_floor || has_road {
                            // An upper floor without a ceiling under it is a bare concrete slab.
                            Some(&roof_texture_data)
                        } else {
                            None
                        };
                        if let Some(tex) = tex {
                            // Fractional world coordinates repeat the texture once per cell.
                            let frac_x = (world_x & (FIXED_ONE as i64 - 1)) as usize;
                            let frac_y = (world_y & (FIXED_ONE as i64 - 1)) as usize;
                            let tx = (tex.width as usize * frac_x) >> FIXED_SHIFT;
                            let ty = (tex.height as usize * frac_y) >> FIXED_SHIFT;

                            let tex_idx = (ty * tex.width as usize + tx) * 4;
                            let texel = &tex.data[tex_idx..tex_idx + 3];
                            pixel[0] = (texel[0] as u16 * alpha >> 8) as u8;
                            pixel[1] = (texel[1] as u16 * alpha >> 8) as u8;
                            pixel[2] = (texel[2] as u16 * alpha >> 8) as u8;
                            *z = distance;
                            drawn += 1;
                        }
                    }
                    world_x += floor_step_x;
                    world_y += floor_step_y;
                }
            }
        });
}

pub fn translate_coordinate_to_camera(
    position: &Position,
    point_dx: f32, // position relative to camera
    point_dy: f32,
    point_z: f32, // height of the bottom in world units
    height_multiplier: f32,
    width: i32,
    height: i32,
    aspect_ratio: f32,
    inv_det: f32,
) -> TranslationResult {
    let half_height = height / 2;
    let half_width = width / 2;

    // inverse camera matrix calculation
    let transform_x =
        inv_det * (position.dir_y * point_dx - position.dir_x * point_dy) / position.plane_length;
    let transform_y = (inv_det * (-position.plane_y * point_dx + position.plane_x * point_dy))
        / position.plane_length;

    let screen_x = ((half_width as f32) * (1.0 + (transform_x / transform_y))) as i32;

    // Screen pixels per world unit of height at this depth.
    let scale = height as f32 / (transform_y * (aspect_ratio * 2.0));
    // to control the pitch/jump; the eyes sit EYE_HEIGHT above the feet, which are this far
    // above the bottom
    let bottom = (half_height + position.pitch) as f32 + (position.eye() - point_z) * scale;
    // since each sprite has a certain height (e.g. 1.1 of the 1 normal height), we multiply by that
    let top = bottom - height_multiplier * scale;
    // Rows whose centres lie between the two. Each edge is rounded once from its exact height,
    // so faces that meet at one height, like a wall and the slab edge above it, share a row edge.
    let (top_row, bottom_row) = (top.round() as i32, bottom.round() as i32);

    TranslationResult {
        screen_x,
        screen_y_ceiling: top_row.min(height),
        distance: transform_y, // this is the perpendicular, not euclidian distance (!)
        full_height: bottom_row - top_row,
    }
}

#[inline(never)]
pub fn draw_sprites(
    position: &Position,
    img_slice: &mut [u8],
    width: i32,
    height: i32,
    column_depth: &mut [f32],
    light_range: i32,
    map_light: i32,
    sprites_texture_map: &TextureMap,
    texture_array: &TextureMetaMap,
    found_sprites: &mut SmallVec<[Sprite; 1024]>,
    depth: &[f32], // floor, ceiling, roof and mesh depth per pixel
) {
    found_sprites.iter_mut().for_each(|sprite| {
        let dx = sprite.x - position.x;
        let dy = sprite.y - position.y;
        sprite.dx = dx;
        sprite.dy = dy;
    });
    // since we should draw those in the distance first, we sort them
    found_sprites.sort_unstable_by(|a, b| {
        b.distance.partial_cmp(&a.distance).unwrap() // sort descending (farther first)
    });

    // for usage in translate_coordinate_to_camera
    let aspect_ratio = height as f32 / width as f32;
    let inv_det = (position.plane_x * position.dir_y - position.dir_x * position.plane_y).abs();

    let sprite_parts_collected: Vec<SpritePart> = found_sprites
        .into_iter()
        .filter_map(|sprite| {
            let projection = translate_coordinate_to_camera(
                position,
                sprite.dx,
                sprite.dy,
                sprite.z,
                sprite.height as f32 / 100.0,
                width,
                height,
                aspect_ratio,
                inv_det,
            );
            // Reject sprites behind the camera or too small to draw safely.
            if projection.distance <= 0.02 || projection.full_height <= 0 {
                return None;
            }
            // Only inspect rows where the sprite actually reaches the screen.
            let visible_start = projection.screen_y_ceiling.max(0) as usize;
            let visible_end =
                (projection.screen_y_ceiling + projection.full_height).clamp(0, height) as usize;
            if visible_start >= visible_end {
                return None;
            }

            let alpha = projection.distance / light_range as f32 - map_light as f32;

            // ensure sprites are always at least a little bit visible - alpha 1 is all black
            let alpha_i = (FIXED_ONE - to_fixed(alpha)).clamp(FIXED_ONE / 8, FIXED_ONE) as i32;

            let texture_meta = texture_array.get(sprite.r#type).unwrap();

            if sprite.r#type == TextureType::WINDOW as i32
                || sprite.r#type == TextureType::DOOR as i32
                || sprite.r#type == TextureType::WALL as i32
                || sprite.r#type == TextureType::ROOF as i32
            // slab edges
            {
                // Skip wall stripes fully hidden by nearer floors, roofs or meshes.
                if (visible_start..visible_end).all(|y| {
                    depth[y * width as usize + sprite.column as usize] <= projection.distance
                }) {
                    return None;
                }
                let texture_data = sprites_texture_map
                    .get_map()
                    .get(&(sprite.r#type, 0))
                    .unwrap();

                let texture_x: i32 = (sprite.fract * texture_meta.width as f32) as i32;

                let inv_sprite_height = texture_meta.height * FIXED_ONE / projection.full_height;
                let inv_sprite_width = 1 * FIXED_ONE / (1);
                return Some(SpritePart {
                    depth: projection.distance,
                    sprite_type: sprite.r#type,
                    sprite_left_x: sprite.column,
                    width: 1,
                    screen_y_ceiling: projection.screen_y_ceiling,
                    height: projection.full_height,
                    tex_x1: texture_x,
                    tex_width: 1,
                    alpha: alpha_i,
                    angle: 0,
                    full_texture_height: texture_meta.height,
                    full_texture_width: texture_meta.width,
                    full_texture_data: texture_data,
                    inv_sprite_height,
                    inv_sprite_width,
                });
            }

            let angle = (sprite.dx as f64).atan2(sprite.dy as f64);

            // will return from -180 to 180
            let angle_i = (((angle).to_degrees() as i32) + 180 + sprite.angle) % 360;

            let mut angle_index = (angle_i) / 45; // Default to 1 if the result is 0

            // if there's no textures for other angles
            if (texture_meta.angles as i32) <= (angle_index) {
                angle_index = 0;
            }
            let texture_data = sprites_texture_map
                .get_map()
                .get(&(sprite.r#type, angle_index))
                .unwrap();

            let texture_aspect_ratio = texture_meta.width as f32 / texture_meta.height as f32;

            let sprite_width = (projection.full_height as f32 * texture_aspect_ratio as f32) as i32;
            if sprite_width <= 0 {
                return None;
            }

            let mut draw_start_x = (-sprite_width / 2 + projection.screen_x).max(0);
            let mut draw_end_x = (sprite_width / 2 + projection.screen_x).min(width - 1);
            if draw_start_x >= draw_end_x {
                return None;
            }

            // advance the non-visible parts
            let mut idx_start = draw_start_x;
            while idx_start < width as i32
                && (projection.distance >= column_depth[idx_start as usize])
                && draw_start_x + 1 < draw_end_x
            {
                draw_start_x += 1;
                idx_start += 1;
            }

            let mut idx_end = draw_end_x;
            while idx_end >= 0
                && (projection.distance >= column_depth[idx_end as usize])
                && draw_end_x - 1 > draw_start_x
            {
                draw_end_x -= 1;
                idx_end -= 1;
            }

            let to_remove_texture = projection.screen_x - (sprite_width / 2);
            let tex_x1 = ((draw_start_x - to_remove_texture) * texture_meta.width) / sprite_width;
            let tex_width = ((draw_end_x - draw_start_x) * texture_meta.width) / sprite_width;

            let inv_sprite_height = texture_meta.height * FIXED_ONE / projection.full_height;
            let inv_sprite_width = tex_width * FIXED_ONE / (draw_end_x - draw_start_x).max(1);
            Some(SpritePart {
                depth: projection.distance,
                sprite_type: sprite.r#type,
                sprite_left_x: draw_start_x as u32,
                width: draw_end_x - draw_start_x,
                screen_y_ceiling: projection.screen_y_ceiling,
                height: projection.full_height,
                tex_x1,
                tex_width,
                alpha: alpha_i,
                angle: angle_i,
                full_texture_height: texture_meta.height,
                full_texture_width: texture_meta.width,
                full_texture_data: texture_data,
                inv_sprite_height,
                inv_sprite_width,
            })
        })
        .collect();

    img_slice
        .par_chunks_mut(4 * width as usize) // One row at a time
        .enumerate()
        .for_each(|(y, row)| {
            let y = y as i32;
            for sprite in sprite_parts_collected.iter() {
                if y < sprite.screen_y_ceiling || y >= sprite.screen_y_ceiling + sprite.height {
                    continue;
                }

                let dy = y - sprite.screen_y_ceiling;
                let tex_y = ((dy * sprite.inv_sprite_height) >> FIXED_SHIFT) as i32;
                let y_tex_idx = tex_y * sprite.full_texture_width;

                for dx in 0..sprite.width {
                    let tex_x =
                        sprite.tex_x1 + ((dx * sprite.inv_sprite_width) >> FIXED_SHIFT) as i32;
                    let tex_idx = ((y_tex_idx + tex_x) * 4) as usize;

                    let texel =
                        unsafe { sprite.full_texture_data.get_unchecked(tex_idx..tex_idx + 4) };

                    let a = texel[3] as u16;
                    if a == 0 {
                        continue;
                    }
                    let mut r = ((texel[0] as i32 * sprite.alpha) >> FIXED_SHIFT) as u8;
                    let mut g = ((texel[1] as i32 * sprite.alpha) >> FIXED_SHIFT) as u8;
                    let mut b = ((texel[2] as i32 * sprite.alpha) >> FIXED_SHIFT) as u8;

                    let x = sprite.sprite_left_x as i32 + dx;
                    let idx = (x * 4) as usize;
                    // A roof or mesh can hide only part of a tree or wall, so check each pixel.
                    let pixel = y as usize * width as usize + x as usize;
                    if sprite.depth >= depth[pixel] {
                        continue;
                    }

                    // alpha blending
                    if a != 255 {
                        let current_texel = unsafe { row.get_unchecked(idx..idx + 3) };

                        let inverted_alpha = 255 - a;
                        r = (((a * r as u16) + (current_texel[0] as u16 * inverted_alpha)) >> 8)
                            as u8;
                        g = (((a * g as u16) + (current_texel[1] as u16 * inverted_alpha)) >> 8)
                            as u8;
                        b = (((a * b as u16) + (current_texel[2] as u16 * inverted_alpha)) >> 8)
                            as u8;
                    }

                    let dst = unsafe { row.get_unchecked_mut(idx..idx + 3) };
                    // dst.copy_from_slice(&[r, g, b]);
                    dst[0] = r;
                    dst[1] = g;
                    dst[2] = b;
                }
            }
        });
}

// Each mesh triangle is three vertices of world-space x, y, z and normal x, y, z,
// followed by the triangle's r, g, b (0-1).
pub const MESH_TRIANGLE_STRIDE: usize = 21;
// Triangles are clipped at this camera depth so vertices behind the eye never project.
const MESH_NEAR_DEPTH: f32 = 0.05;
// Screen rows per rasterization band; each band is filled by one thread.
const MESH_BAND_ROWS: usize = 8;

// Signed doubled area of (a, b, p); its sign tells which side of a->b the point is on.
#[inline(always)]
fn edge(ax: f32, ay: f32, bx: f32, by: f32, px: f32, py: f32) -> f32 {
    (bx - ax) * (py - ay) - (by - ay) * (px - ax)
}

// Clip a camera-space polygon (lateral, depth, height, shade) to depth >= MESH_NEAR_DEPTH.
fn clip_to_near_plane(vertices: &[[f32; 4]]) -> SmallVec<[[f32; 4]; 4]> {
    let mut clipped = SmallVec::new();
    for i in 0..vertices.len() {
        let a = vertices[i];
        let b = vertices[(i + 1) % vertices.len()];
        let a_inside = a[1] >= MESH_NEAR_DEPTH;
        let b_inside = b[1] >= MESH_NEAR_DEPTH;
        if a_inside {
            clipped.push(a);
        }
        if a_inside != b_inside {
            let t = (MESH_NEAR_DEPTH - a[1]) / (b[1] - a[1]);
            clipped.push([0, 1, 2, 3].map(|k| a[k] + (b[k] - a[k]) * t));
        }
    }
    clipped
}

// Whether a mesh triangle's outside faces away from the eye. On a closed model such faces
// are always covered by its near side. The vertex normals decide which side is outside,
// so winding order does not matter.
fn faces_away_from(t: &[f32], eye: [f32; 3]) -> bool {
    let vertex = |i: usize| [t[i * 6], t[i * 6 + 1], t[i * 6 + 2]];
    let (a, b, c) = (vertex(0), vertex(1), vertex(2));
    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let face = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let outward: f32 = (0..3)
        .map(|k| face[k] * (t[3 + k] + t[9 + k] + t[15 + k]))
        .sum();
    let towards_triangle: f32 = (0..3).map(|k| face[k] * (a[k] - eye[k])).sum();
    // Same sign: the outside normal points along the view ray, i.e. away from the eye.
    outward * towards_triangle > 0.0
}

// Project world-space triangles with the sprite camera transform and fill them per pixel.
// Tests and writes the shared depth buffer, which already holds floors, ceilings and roofs;
// draw_sprites_wasm runs after it and skips wall and sprite pixels behind any of them.
#[inline(never)]
pub fn draw_meshes(
    position: &Position,
    img_slice: &mut [u8],
    width: i32,
    height: i32,
    meshes: &[&[f32]], // each a run of triangles in MESH_TRIANGLE_STRIDE layout
    depth_buffer: &mut [f32], // per-pixel depth of floors, ceilings and roofs; meshes add theirs
    light_range: i32,
    map_light: i32,
) {
    if meshes.iter().all(|mesh| mesh.len() < MESH_TRIANGLE_STRIDE) {
        return;
    }
    let half_width = (width / 2) as f32;
    let middle_view_y = height as f32 * 0.5 + position.pitch as f32;
    let eye = position.eye();
    // Same scale as translate_coordinate_to_camera, so depths compare with walls and sprites.
    let scale = (position.plane_x * position.dir_y - position.dir_x * position.plane_y).abs()
        / position.plane_length;
    // Fixed sun direction; surfaces are lit from either side so winding order does not matter.
    let light = [0.4, 0.3, 0.866_f32];

    let screen_triangles: Vec<ScreenTriangle> = meshes
        .par_iter()
        .flat_map(|mesh| mesh.par_chunks_exact(MESH_TRIANGLE_STRIDE))
        .flat_map_iter(|t| {
            // Camera-space vertices with their light level; normals are unit length.
            let camera: [[f32; 4]; 3] = [0, 1, 2].map(|i| {
                let v = &t[i * 6..i * 6 + 6];
                let dx = v[0] - position.x;
                let dy = v[1] - position.y;
                let lit = (v[3] * light[0] + v[4] * light[1] + v[5] * light[2]).abs();
                [
                    scale * (position.dir_y * dx - position.dir_x * dy),
                    scale * (-position.plane_y * dx + position.plane_x * dy),
                    v[2],
                    0.35 + 0.65 * lit.min(1.0),
                ]
            });

            // Skip triangles entirely behind the eye or beside the view (each test is a
            // half-space through the eye that contains no visible pixel).
            let outside = camera.iter().all(|p| p[1] < MESH_NEAR_DEPTH)
                || camera.iter().all(|p| p[0] > p[1])
                || camera.iter().all(|p| p[0] < -p[1]);
            let clipped = if outside || faces_away_from(t, [position.x, position.y, eye]) {
                SmallVec::new()
            } else {
                clip_to_near_plane(&camera)
            };

            // Darken with distance like sprites do, using the triangle's average depth.
            let depth = camera.iter().map(|p| p[1]).sum::<f32>() / 3.0;
            let fog = (1.0 - (depth / light_range as f32 - map_light as f32)).clamp(0.125, 1.0);
            let color = [t[18], t[19], t[20]].map(|c| c * fog * 255.0);

            // Screen x, y, 1 / depth and shade / depth, which interpolate linearly on screen.
            let projected: SmallVec<[[f32; 4]; 4]> = clipped
                .iter()
                .map(|p| {
                    [
                        half_width * (1.0 + p[0] / p[1]),
                        middle_view_y + (half_width / p[1]) * (eye - p[2]),
                        1.0 / p[1],
                        p[3] / p[1],
                    ]
                })
                .collect();

            // Fan-triangulate the clipped polygon (3 or 4 vertices).
            (1..projected.len().saturating_sub(1)).filter_map(move |i| {
                let corners = [projected[0], projected[i], projected[i + 1]];
                let xs = corners.map(|c| c[0]);
                let ys = corners.map(|c| c[1]);
                let min_x = (xs.iter().cloned().fold(f32::MAX, f32::min).floor() as i32).max(0);
                let max_x =
                    (xs.iter().cloned().fold(f32::MIN, f32::max).ceil() as i32).min(width - 1);
                let min_y = (ys.iter().cloned().fold(f32::MAX, f32::min).floor() as i32).max(0);
                let max_y =
                    (ys.iter().cloned().fold(f32::MIN, f32::max).ceil() as i32).min(height - 1);
                if min_x > max_x || min_y > max_y {
                    return None;
                }
                // Dividing by the signed area accepts either winding.
                let area = edge(xs[0], ys[0], xs[1], ys[1], xs[2], ys[2]);
                if area.abs() < f32::EPSILON {
                    return None;
                }
                // edge(a, b, p) as a plane in p, scaled by 1 / area.
                let plane = |a: usize, b: usize| {
                    [
                        -(ys[b] - ys[a]) / area,
                        (xs[b] - xs[a]) / area,
                        ((ys[b] - ys[a]) * xs[a] - (xs[b] - xs[a]) * ys[a]) / area,
                    ]
                };
                let w0 = plane(1, 2);
                let w1 = plane(2, 0);
                let w2 = [-w0[0] - w1[0], -w0[1] - w1[1], 1.0 - w0[2] - w1[2]];
                // A vertex value as a plane: w0 * v0 + w1 * v1 + w2 * v2, with w2 = 1 - w0 - w1.
                let interpolate = |k: usize| {
                    let v = corners.map(|c| c[k]);
                    let mut p = [0, 1, 2].map(|j| w0[j] * (v[0] - v[2]) + w1[j] * (v[1] - v[2]));
                    p[2] += v[2];
                    p
                };
                Some(ScreenTriangle {
                    weights: [w0, w1, w2],
                    inv_depth: interpolate(2),
                    shade: interpolate(3),
                    nearest: corners[0][2].max(corners[1][2]).max(corners[2][2]),
                    color,
                    min_x,
                    max_x,
                    min_y,
                    max_y,
                })
            })
        })
        .collect();

    // Draw nearest triangles first so pixels hidden behind them fail the depth test before
    // any shading work.
    let mut screen_triangles = screen_triangles;
    screen_triangles.par_sort_unstable_by(|a, b| b.nearest.total_cmp(&a.nearest));

    // Bucket triangles into bands of rows so each band only visits triangles that touch it.
    let band_count = (height as usize).div_ceil(MESH_BAND_ROWS);
    let mut bands: Vec<Vec<u32>> = vec![Vec::new(); band_count];
    for (index, tri) in screen_triangles.iter().enumerate() {
        let first = tri.min_y as usize / MESH_BAND_ROWS;
        let last = tri.max_y as usize / MESH_BAND_ROWS;
        for band in &mut bands[first..=last] {
            band.push(index as u32);
        }
    }

    let width = width as usize;
    img_slice
        .par_chunks_mut(4 * width * MESH_BAND_ROWS)
        .zip(depth_buffer.par_chunks_mut(width * MESH_BAND_ROWS))
        .zip(bands.par_iter())
        .enumerate()
        .for_each(|(band, ((pixels, depths), triangles))| {
            let band_top = band * MESH_BAND_ROWS;
            let band_rows = depths.len() / width;
            for &index in triangles {
                let tri = &screen_triangles[index as usize];
                let first_row = (tri.min_y as usize).max(band_top);
                let last_row = (tri.max_y as usize).min(band_top + band_rows - 1);
                for y in first_row..=last_row {
                    let py = y as f32 + 0.5;
                    // Each weight is linear in x along the row; keep the x range where all are >= 0.
                    let mut left = tri.min_x as f32 + 0.5;
                    let mut right = tri.max_x as f32 + 0.5;
                    for w in &tri.weights {
                        let at_zero = w[1] * py + w[2];
                        if w[0] > f32::EPSILON {
                            left = left.max(-at_zero / w[0]);
                        } else if w[0] < -f32::EPSILON {
                            right = right.min(-at_zero / w[0]);
                        } else if at_zero < 0.0 {
                            right = f32::MIN;
                        }
                    }
                    if left > right {
                        continue;
                    }
                    let first_x = (left - 0.5).ceil() as usize;
                    let last_x = ((right - 0.5).floor() as usize).min(width - 1);
                    let row_start = (y - band_top) * width;
                    let inv_depth_row = tri.inv_depth[1] * py + tri.inv_depth[2];
                    let shade_row = tri.shade[1] * py + tri.shade[2];
                    for x in first_x..=last_x {
                        let px = x as f32 + 0.5;
                        // Hidden when depth >= d, i.e. inv_depth * d <= 1, so hidden pixels skip
                        // the division. An infinite d (nothing drawn there yet) never hides.
                        let inv_depth = tri.inv_depth[0] * px + inv_depth_row;
                        if inv_depth * depths[row_start + x] <= 1.0 {
                            continue;
                        }
                        let depth = 1.0 / inv_depth;
                        depths[row_start + x] = depth;
                        // Perspective-correct light level between the vertices.
                        let shade = (tri.shade[0] * px + shade_row) * depth;
                        let pixel = (row_start + x) * 4;
                        for k in 0..3 {
                            pixels[pixel + k] = (tri.color[k] * shade).clamp(0.0, 255.0) as u8;
                        }
                    }
                }
            }
        });
}

#[cfg(test)]
#[path = "tests/mesh.rs"]
mod mesh_tests;

#[cfg(test)]
#[path = "tests/collision.rs"]
mod collision_tests;

#[cfg(test)]
#[path = "tests/snapshots.rs"]
mod snapshot_tests;

#[cfg(test)]
#[path = "tests/rotate_view.rs"]
mod rotate_view_tests;

#[cfg(test)]
#[path = "tests/player.rs"]
mod player_tests;

#[cfg(test)]
#[path = "tests/stories.rs"]
mod stories_tests;

#[cfg(test)]
#[path = "tests/stairs.rs"]
mod stairs_tests;

#[inline(never)]
pub fn draw_background_image_prescaled(
    position: &Position,
    background: &Background,
    img_slice: &mut [u8],
    width: i32,
    height: i32,
) {
    let direction = position.dir_x.atan2(position.dir_y) + PI;

    let pre_scaled = &background.get_data();
    let sky_width = background.get_width();

    let circle = 2.0 * std::f32::consts::PI;
    let mut left_offset = ((direction / circle) * (sky_width as f32)) as i32;
    if left_offset < 0 {
        left_offset += sky_width;
    }

    let pre_scaled_len = pre_scaled.len();
    let sky_w_bytes = (sky_width * 4) as usize;
    let screen_w_bytes = (width * 4) as usize;
    let start = ((left_offset * 4) as usize) % sky_w_bytes;
    let end = start + screen_w_bytes;

    img_slice
        .par_chunks_mut((width * 4) as usize)
        .enumerate()
        .for_each(|(y, row)| {
            // Extend panorama edges when pitching so no pixels retain the previous frame.
            let screen_y_pitch = (y as i32 - position.pitch).clamp(0, height - 1);

            let row_start = screen_y_pitch as usize * sky_w_bytes;

            let idx_start = row_start + start;
            if end <= sky_w_bytes {
                let idx_end = row_start + end;
                if idx_end <= pre_scaled_len {
                    row.copy_from_slice(&pre_scaled[idx_start..idx_end]);
                }
            } else {
                let first_part = sky_w_bytes - start;
                let idx_end1 = row_start + sky_w_bytes;
                if idx_end1 <= pre_scaled_len {
                    row[..first_part].copy_from_slice(&pre_scaled[idx_start..idx_end1]);
                }

                let idx_start2 = row_start;
                let idx_end2 = row_start + (screen_w_bytes - first_part);
                if idx_end2 <= pre_scaled_len {
                    row[first_part..].copy_from_slice(&pre_scaled[idx_start2..idx_end2]);
                }
            }
        });
}

// Furthest the view pitches up or down, in screen pixels.
const MAX_PITCH: f32 = 200.0;

// Callers pass distances and angles already scaled by their speed and the frame time.
impl Player {
    // Standing at x, y with feet at z, looking along dir; plane is the camera plane, whose
    // length relative to dir sets the field of view.
    pub fn new(x: f32, y: f32, z: f32, dir_x: f32, dir_y: f32, plane_x: f32, plane_y: f32) -> Self {
        Player {
            x,
            y,
            z,
            dir_x,
            dir_y,
            plane_x,
            plane_y,
            pitch: 0.0,
            plane_length: plane_x.abs().max(plane_y.abs()),
            jetpack_active: false,
        }
    }

    // The camera for render.
    pub fn position(&self) -> Position {
        Position {
            x: self.x,
            y: self.y,
            map_x: self.x.floor() as i32,
            map_y: self.y.floor() as i32,
            dir_x: self.dir_x,
            dir_y: self.dir_y,
            plane_x: self.plane_x,
            plane_y: self.plane_y,
            pitch: self.pitch as i32,
            z: self.z,
            plane_length: self.plane_length,
        }
    }

    pub fn x(&self) -> f32 {
        self.x
    }

    pub fn y(&self) -> f32 {
        self.y
    }

    pub fn z(&self) -> f32 {
        self.z
    }

    pub fn dir_x(&self) -> f32 {
        self.dir_x
    }

    pub fn dir_y(&self) -> f32 {
        self.dir_y
    }

    pub fn plane_x(&self) -> f32 {
        self.plane_x
    }

    pub fn plane_y(&self) -> f32 {
        self.plane_y
    }

    pub fn pitch(&self) -> f32 {
        self.pitch
    }

    pub fn jetpack_active(&self) -> bool {
        self.jetpack_active
    }

    // The story the feet are in; above the top story, the top story.
    pub fn story(&self, world: &World) -> usize {
        (self.z.max(0.0).floor() as usize).min(world.stories() - 1)
    }

    // Turn by angle radians; positive turns left.
    pub fn rotate(&mut self, angle: f32) {
        (self.dir_x, self.dir_y, self.plane_x, self.plane_y) =
            rotate_view(angle, self.dir_x, self.dir_y, self.plane_x, self.plane_y);
    }

    // Move along the view; negative distances walk back. Walls, windows and colliding models
    // stop it; steps up to STEP_UP high are climbed, and walked down unless hovering.
    pub fn walk(&mut self, distance: f32, world: &World) {
        (self.x, self.y, self.z) = walk(
            self.x,
            self.y,
            self.dir_x,
            self.dir_y,
            self.z,
            distance,
            self.jetpack_active,
            world,
        );
    }

    // Move up (positive) or down, then apply fall_distance of gravity unless hovering.
    // Landing switches hovering off, so walking off an edge causes a fall.
    pub fn move_vertical(&mut self, distance: f32, fall_distance: f32, world: &World) {
        let (z, landed) = move_vertical(
            self.x,
            self.y,
            self.z,
            distance,
            fall_distance,
            self.jetpack_active,
            world,
        );
        self.z = z;
        if landed {
            self.jetpack_active = false;
        }
    }

    // Switch hovering on, then move vertically; hovering stays on after flying stops.
    pub fn fly(&mut self, distance: f32, fall_distance: f32, world: &World) {
        self.jetpack_active = true;
        self.move_vertical(distance, fall_distance, world);
    }

    // Pitch the view by delta pixels, positive up, within MAX_PITCH.
    pub fn look(&mut self, delta: f32) {
        self.pitch = (self.pitch + delta).clamp(-MAX_PITCH, MAX_PITCH);
    }

    // Bring the pitch back towards level by up to amount pixels, in whole pixels.
    pub fn level_pitch(&mut self, amount: f32) {
        if self.pitch > 0.0 {
            self.pitch = (self.pitch - amount).max(0.0).floor();
        } else if self.pitch < 0.0 {
            self.pitch = (self.pitch + amount).min(0.0).floor();
        }
    }
}

// Turn the view by angle radians, left when positive; return the rotated direction and
// camera plane as dir x, dir y, plane x, plane y.
pub fn rotate_view(
    angle: f32,
    dir_x: f32,
    dir_y: f32,
    plane_x: f32,
    plane_y: f32,
) -> (f32, f32, f32, f32) {
    let (sin_a, cos_a) = angle.sin_cos();
    (
        dir_x * cos_a - dir_y * sin_a,
        dir_x * sin_a + dir_y * cos_a,
        plane_x * cos_a - plane_y * sin_a,
        plane_x * sin_a + plane_y * cos_a,
    )
}

// Apply vertical movement and collisions; return the feet height and whether they landed.
pub fn move_vertical(
    x: f32,               // Player's world x coordinate.
    y: f32,               // Player's world y coordinate.
    z: f32,               // Feet height in world units.
    distance: f32,        // Requested vertical travel in world units; positive means up.
    fall_distance: f32,   // Downward travel to apply when gravity is active.
    jetpack_active: bool, // Hover instead of applying gravity while airborne.
    world: &World,        // Grid and colliding models.
) -> (f32, bool) {
    let terrain = world.terrain();
    let support = support_at(x, y, z, terrain);
    let mut next_z = (z + distance).max(support);
    if !jetpack_active && distance > 0.0 {
        // D-key jumping reaches half a world unit above the ground or roof.
        next_z = next_z.min(support + 0.5);
    }
    if let Some(ceiling) = ceiling_at(x, y, z, terrain) {
        // Keep the eyes just below the ceiling.
        next_z = next_z.min(highest_feet_under(ceiling));
    }
    let landed = distance < 0.0 && next_z <= support;
    if !jetpack_active || landed {
        // Gravity stops at the walking surface; hovering disables it until landing.
        next_z = (next_z - fall_distance).max(support);
    }
    (next_z, landed)
}

// What holds up feet at height z at world x/y: the highest floor, roof or wall top at or below
// them, or else the ground; a colliding model's top under the player may be higher.
fn support_at(x: f32, y: f32, z: f32, terrain: Terrain) -> f32 {
    // The highest floor, roof or wall top at or below the feet supports them, or else the
    // ground; a solid model's top under the feet may be higher.
    let floor = (1..=terrain.stories)
        .rev()
        .filter(|&plane| z >= plane as f32 - COLLISION_EPSILON)
        .find_map(|plane| {
            plane_cover_at(plane, x, y, terrain.grid, terrain.size).map(|(_, top)| top)
        })
        .unwrap_or(0.0);
    let (first, last) = (
        (
            (x - PLAYER_RADIUS).floor() as i32,
            (y - PLAYER_RADIUS).floor() as i32,
        ),
        (
            (x + PLAYER_RADIUS).floor() as i32,
            (y + PLAYER_RADIUS).floor() as i32,
        ),
    );
    floor.max(solid_support_at(
        x,
        y,
        z,
        &terrain.solids.boxes_in(first, last),
    ))
}

// The lowest ceiling, floor or wall bottom above feet at height z at world x/y, which caps
// them; None where nothing does.
fn ceiling_at(x: f32, y: f32, z: f32, terrain: Terrain) -> Option<f32> {
    // The lowest ceiling, floor or wall bottom above the feet caps them.
    (1..=terrain.stories)
        .filter(|&plane| z < plane as f32 - COLLISION_EPSILON)
        .find_map(|plane| {
            plane_cover_at(plane, x, y, terrain.grid, terrain.size).map(|(underside, _)| underside)
        })
}

// The highest the feet go under a ceiling: the eyes stay just below it.
fn highest_feet_under(ceiling: f32) -> f32 {
    ceiling - EYE_HEIGHT - 0.01
}

// What is solid at plane h, the floor of story h and the ceiling or roof of story h - 1, at
// world x/y, as its underside and top heights: a slab over the cell, one slab thick under the
// plane; or else the top of a wall below the plane, one slab thickness under it, and the
// bottom of a wall above it, at the plane. The floor pass draws the same coverage.
fn plane_cover_at(plane: usize, x: f32, y: f32, grid: &[u64], size: usize) -> Option<(f32, f32)> {
    let (cell_x, cell_y) = (x.floor() as i32, y.floor() as i32);
    let value_in =
        |story: i32| get_grid_value(cell_x, cell_y, size as i32, story_layer(grid, size, story));
    let (below, above) = (value_in(plane as i32 - 1), value_in(plane as i32));
    let (local_x, local_y) = (x - x.floor(), y - y.floor());
    let height = plane as f32;
    if slab_at(below, above) {
        return Some((height - SLAB_THICKNESS, height));
    }
    let wall_top = inside_wall_footprint(below, local_x, local_y);
    let wall_bottom = inside_wall_footprint(above, local_x, local_y);
    match (wall_top, wall_bottom) {
        (true, true) => Some((height - SLAB_THICKNESS, height)),
        (true, false) => Some((height - SLAB_THICKNESS, height - SLAB_THICKNESS)),
        (false, true) => Some((height, height)),
        (false, false) => None,
    }
}

// How far the player's centre keeps from the sides of walls, windows and colliding models.
const PLAYER_RADIUS: f32 = 0.2;
const COLLISION_EPSILON: f32 = 0.000001;
// The highest step the feet climb by walking, and follow down unless hovering: 30 cm where a
// world unit is 3 m. Stairs' steps are at most this high.
pub const STEP_UP: f32 = 0.1;
// Walking moves at most this far per collision test, half a stair tread, so a long step after
// a slow frame still climbs or descends stairs one step at a time.
const WALK_SUBSTEP: f32 = 0.05;

// Walls and windows of one cell in one story as world boxes from the story's floor to their
// tops, one slab thickness under the story's top; doors stay passable.
fn wall_boxes(
    value: u64,
    cell_x: i32,
    cell_y: i32,
    story: usize,
) -> impl Iterator<Item = CollisionBox> {
    let (x, y) = (cell_x as f32, cell_y as f32);
    wall_slots(value)
        .into_iter()
        .filter(|(_, door)| !door)
        .map(move |(r, _)| CollisionBox {
            min_x: x + r[0],
            min_y: y + r[1],
            max_x: x + r[2],
            max_y: y + r[3],
            bottom: story as f32,
            top: story as f32 + 1.0 - SLAB_THICKNESS,
        })
}

// Every wall, window, slab and model box in the cells overlapping the area.
fn collision_boxes(
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
    terrain: Terrain,
) -> Vec<CollisionBox> {
    let (grid, size, stories) = (terrain.grid, terrain.size as i32, terrain.stories);
    let first = (min_x.floor() as i32, min_y.floor() as i32);
    let last = (max_x.floor() as i32, max_y.floor() as i32);
    // Solid models are stored once and listed by id, so one spanning cells comes back once.
    let mut boxes = terrain.solids.boxes_in(first, last);
    for story in 0..stories {
        let layer = story_layer(grid, size as usize, story as i32);
        let layer_above = story_layer(grid, size as usize, story as i32 + 1);
        for cell_y in first.1..=last.1 {
            for cell_x in first.0..=last.0 {
                let value = get_grid_value(cell_x, cell_y, size, layer);
                boxes.extend(wall_boxes(value, cell_x, cell_y, story));
                // The slab at the top of this story blocks walking into its thickness.
                if slab_at(value, get_grid_value(cell_x, cell_y, size, layer_above)) {
                    let top = story as f32 + 1.0;
                    boxes.push(CollisionBox {
                        min_x: cell_x as f32,
                        min_y: cell_y as f32,
                        max_x: cell_x as f32 + 1.0,
                        max_y: cell_y as f32 + 1.0,
                        bottom: top - SLAB_THICKNESS,
                        top,
                    });
                }
            }
        }
    }
    boxes
}

// Whether the step from (x, y) to (next_x, next_y) runs into the box widened by the player
// radius, with feet below its top and eyes above its bottom. The whole step is tested, so
// long steps after slow frames cannot pass through. A player already inside a box may walk
// out of it.
// A box whose top is no more than climb above the feet does not block.
fn step_enters_box(
    x: f32,
    y: f32,
    next_x: f32,
    next_y: f32,
    z: f32,
    climb: f32,
    b: &CollisionBox,
) -> bool {
    let (min_x, min_y) = (b.min_x - PLAYER_RADIUS, b.min_y - PLAYER_RADIUS);
    let (max_x, max_y) = (b.max_x + PLAYER_RADIUS, b.max_y + PLAYER_RADIUS);
    if z + climb >= b.top - COLLISION_EPSILON
        || z + EYE_HEIGHT <= b.bottom + COLLISION_EPSILON
        || (x > min_x && x < max_x && y > min_y && y < max_y)
    {
        return false;
    }
    // Clip the step to the box one axis at a time; it enters when a part remains.
    let (mut enter, mut exit) = (0.0f32, 1.0f32);
    for (start, delta, low, high) in [(x, next_x - x, min_x, max_x), (y, next_y - y, min_y, max_y)]
    {
        if delta == 0.0 {
            if start <= low || start >= high {
                return false;
            }
        } else {
            let (a, b) = ((low - start) / delta, (high - start) / delta);
            enter = enter.max(a.min(b));
            exit = exit.min(a.max(b));
        }
    }
    enter < exit
}

// The highest solid top under the player that the feet are at or above; 0 is the ground.
// A box holds the player up while it is within the player's radius, the same widened box
// walking collides with, so feet climbing a step rise as soon as the player reaches it.
fn solid_support_at(x: f32, y: f32, z: f32, solids: &[CollisionBox]) -> f32 {
    solids
        .iter()
        .filter(|s| {
            x > s.min_x - PLAYER_RADIUS
                && x < s.max_x + PLAYER_RADIUS
                && y > s.min_y - PLAYER_RADIUS
                && y < s.max_y + PLAYER_RADIUS
        })
        .filter(|s| z >= s.top - COLLISION_EPSILON)
        .fold(0.0, |top, s| top.max(s.top))
}

// Where a step of (dx, dy) ends: the full step, else its x or y part to slide along a box.
// Returns the feet height there too. Feet climb onto anything up to STEP_UP above them if the
// eyes still fit under the ceiling there; feet standing on something follow it down by up to
// STEP_UP unless hovering, and a larger drop is left to gravity.
fn walk_step(
    x: f32,
    y: f32,
    z: f32,
    dx: f32,
    dy: f32,
    hovering: bool,
    terrain: Terrain,
) -> (f32, f32, f32) {
    let boxes = collision_boxes(
        x.min(x + dx) - PLAYER_RADIUS,
        y.min(y + dy) - PLAYER_RADIUS,
        x.max(x + dx) + PLAYER_RADIUS,
        y.max(y + dy) + PLAYER_RADIUS,
        terrain,
    );
    let standing = z <= support_at(x, y, z, terrain) + COLLISION_EPSILON;
    // The feet height after stepping to next_x/next_y, or None when something blocks it.
    let feet_after = |next_x: f32, next_y: f32| {
        if boxes
            .iter()
            .any(|b| step_enters_box(x, y, next_x, next_y, z, STEP_UP, b))
        {
            return None;
        }
        let climbed = support_at(next_x, next_y, z + STEP_UP, terrain);
        if climbed > z {
            let fits = ceiling_at(next_x, next_y, climbed, terrain)
                .is_none_or(|ceiling| climbed <= highest_feet_under(ceiling) + COLLISION_EPSILON);
            return fits.then_some(climbed);
        }
        let below = support_at(next_x, next_y, z, terrain);
        if standing && !hovering && z - below <= STEP_UP + COLLISION_EPSILON {
            return Some(below);
        }
        Some(z)
    };
    [(x + dx, y + dy), (x + dx, y), (x, y + dy)]
        .into_iter()
        .find_map(|(next_x, next_y)| feet_after(next_x, next_y).map(|z| (next_x, next_y, z)))
        .unwrap_or((x, y, z))
}

// Move along the view direction unless a wall, window or colliding model is in the way, in
// substeps of at most WALK_SUBSTEP; return the new x, y and feet height.
pub fn walk(
    x: f32,
    y: f32,
    dir_x: f32,
    dir_y: f32,
    z: f32,         // Feet height; feet up to STEP_UP below a box's top climb onto it.
    distance: f32,  // Requested travel in world units; negative walks back.
    hovering: bool, // Hovering feet do not follow steps down.
    world: &World,  // Grid and colliding models.
) -> (f32, f32, f32) {
    let substeps = (distance.abs() / WALK_SUBSTEP).ceil().max(1.0);
    let (dx, dy) = (dir_x * distance / substeps, dir_y * distance / substeps);
    let mut at = (x, y, z);
    for _ in 0..substeps as usize {
        at = walk_step(at.0, at.1, at.2, dx, dy, hovering, world.terrain());
    }
    at
}
