use super::*;

fn area(x: i32, y: i32, w: i32, h: i32, floor: bool, ceiling: bool, story: usize) -> Placement {
    Placement::Area(Area {
        x,
        y,
        w,
        h,
        floor,
        ceiling,
        road: false,
        story,
    })
}

// A wall along x (north) from (x, y), 0.1 thick.
fn wall(x: f64, y: f64, length: f64, story: usize) -> Placement {
    Placement::Segment(Segment {
        kind: SegmentKind::Wall,
        direction: Direction::North,
        x,
        y,
        length,
        thickness: 0.1,
        story,
    })
}

fn build(size: usize, stories: usize, placements: &[Placement]) -> World {
    let mut world = World::new(size, stories);
    for &placement in placements {
        world.add(placement).unwrap();
    }
    world
}

// Two stories indoors over a 6 by 6 grid. With a gap, cell (3, 3) has no slab between them:
// no ceiling on the ground story and no floor on the upper one.
fn two_stories(gap: bool) -> Vec<Placement> {
    let mut placements = vec![
        area(0, 0, 6, 6, true, true, 0),
        area(0, 0, 6, 6, true, true, 1),
    ];
    if gap {
        placements.push(area(3, 3, 1, 1, true, false, 0));
        placements.push(area(3, 3, 1, 1, false, true, 1));
    }
    placements
}

// Facing north (-y) like the game's spawn, with the camera plane along -x.
fn player_at(x: f32, y: f32, z: f32) -> Player {
    Player::new(x, y, z, 0.0, -1.0, -1.1, 0.0)
}

#[test]
fn placements_go_into_their_storys_layer() {
    let world = build(
        3,
        2,
        &[area(1, 1, 1, 1, true, false, 1), wall(0.0, 2.0, 3.0, 1)],
    );
    assert_eq!(world.grid().len(), 18);
    let (ground, upper) = (
        story_layer(world.grid(), 3, 0),
        story_layer(world.grid(), 3, 1),
    );
    assert!(ground.iter().all(|&value| value == 0));
    assert_eq!(upper[4], 0x2);
    assert_eq!(get_bits(upper[7], 12), 1);
    assert!(story_layer(world.grid(), 3, 2).is_empty());
}

#[test]
fn a_story_past_the_top_is_rejected() {
    let mut world = World::new(3, 2);
    assert_eq!(
        world.add(area(0, 0, 1, 1, true, false, 2)),
        Err("area is on story 2, but the world has 2 stories".to_string())
    );
    for _ in 0..3 {
        world.add(wall(0.0, 1.0, 1.0, 1)).unwrap();
    }
    assert_eq!(
        world.add(wall(0.0, 1.0, 1.0, 1)),
        Err("cell (0, 1) of story 1 needs 4 segments; a cell holds at most 3".to_string())
    );
}

#[test]
fn an_upper_story_wall_blocks_only_on_that_story() {
    let world = build(3, 2, &[wall(0.0, 1.0, 3.0, 1)]);
    let mut below = player_at(1.5, 2.5, 0.0);
    for _ in 0..40 {
        below.walk(0.05, &world);
    }
    assert!(
        below.y() < 1.0,
        "the ground story is open: y = {}",
        below.y()
    );

    let mut above = player_at(1.5, 2.5, 1.0);
    for _ in 0..40 {
        above.walk(0.05, &world);
    }
    assert!(above.y() > 1.1, "walked into the wall: y = {}", above.y());
}

#[test]
fn flying_through_a_gap_reaches_the_upper_floor() {
    let world = build(6, 2, &two_stories(true));
    let mut player = player_at(3.5, 3.5, 0.0);
    // Up through the gap; the upper story's ceiling, the underside of the slab at height 2,
    // caps the eyes just under 1.9.
    player.fly(1.2, 0.1, &world);
    assert!((player.z() - 1.2).abs() < 1e-6, "z = {}", player.z());
    player.fly(1.0, 0.1, &world);
    let cap = 2.0 - SLAB_THICKNESS - EYE_HEIGHT - 0.01;
    assert!((player.z() - cap).abs() < 1e-5, "z = {}", player.z());
    // Across onto the upper floor, then down until landing on it.
    player.walk(1.0, &world);
    // Walking adds up substeps, so allow for rounding.
    assert!((player.y() - 2.5).abs() < 1e-5, "y = {}", player.y());
    player.move_vertical(-1.0, 0.1, &world);
    assert_eq!(player.z(), 1.0);
    assert!(!player.jetpack_active());
    // Standing there, gravity keeps the feet on the floor.
    player.move_vertical(0.0, 0.1, &world);
    assert_eq!(player.z(), 1.0);
}

#[test]
fn a_ceiling_without_a_gap_caps_flight() {
    let world = build(6, 2, &two_stories(true));
    let mut player = player_at(1.5, 1.5, 0.0);
    player.fly(1.0, 0.1, &world);
    // The slab's underside is at 0.9, one slab thickness under the upper floor; the eyes stay
    // just under it.
    let cap = 1.0 - SLAB_THICKNESS - EYE_HEIGHT - 0.01;
    assert!((player.z() - cap).abs() < 1e-5, "z = {}", player.z());
}

#[test]
fn a_slab_blocks_walking_into_its_thickness() {
    let world = build(6, 2, &two_stories(true));
    // Hovering in the gap with the body across the slab, the player cannot leave the gap.
    let mut player = player_at(3.5, 3.5, 0.6);
    for _ in 0..20 {
        player.walk(0.05, &world);
    }
    assert!(player.y() > 3.0, "walked into the slab: y = {}", player.y());
    // Above the upper floor, or under the ceiling, the slab is no obstacle.
    for z in [1.0, 1.0 - SLAB_THICKNESS - EYE_HEIGHT - 0.01] {
        let mut player = player_at(3.5, 3.5, z);
        for _ in 0..20 {
            player.walk(0.05, &world);
        }
        assert!(player.y() < 2.6, "stopped at z = {z}: y = {}", player.y());
    }
}

#[test]
fn a_gap_shows_the_edge_of_the_slab_beyond_it() {
    // From under the gap, looking north out of it: the slab at height 1 starts at y = 3.
    let world = build(6, 2, &two_stories(true));
    let width = 41;
    let position = player_at(3.5, 3.9, 0.0).position();
    let (_, _, _, hits) = raycast_column(width / 2, &position, &world, width, 40, 64, false, false);
    let edges: Vec<&Sprite> = hits
        .iter()
        .filter(|hit| hit.r#type == TextureType::ROOF as i32)
        .collect();
    assert_eq!(edges.len(), 1, "hits: {:?}", hit_ys(&hits));
    let edge = edges[0];
    assert!((edge.y - 3.0).abs() < 1e-5, "edge at y = {}", edge.y);
    assert!((edge.z - (1.0 - SLAB_THICKNESS)).abs() < 1e-6 && edge.height == 10);
}

// The middle column's ray from (3.5, 4.5) looking north, with feet at z: past a ground story
// wall at y = 1 to 1.1 and an upper story wall at y = 0 to 0.1.
fn middle_ray(world: &World, z: f32) -> (f32, SmallVec<[Sprite; 4]>) {
    let width = 41;
    let position = player_at(3.5, 4.5, z).position();
    let (depth, _, _, hits) =
        raycast_column(width / 2, &position, world, width, 40, 64, false, false);
    (depth, hits)
}

fn walls(gap: bool) -> World {
    let mut placements = two_stories(gap);
    placements.push(wall(0.0, 1.0, 6.0, 0));
    placements.push(wall(0.0, 0.0, 6.0, 1));
    build(6, 2, &placements)
}

#[test]
fn a_ceiling_hides_upper_walls_past_a_ground_wall() {
    let (depth, hits) = middle_ray(&walls(false), 0.0);
    assert!(depth.is_finite());
    assert!(!hits.is_empty() && hits.iter().all(|hit| hit.z == 0.0));
}

#[test]
fn upper_walls_show_through_a_gap() {
    let (depth, hits) = middle_ray(&walls(true), 0.0);
    // Past the ground wall the upper story stays in view up to its own wall, 4.4 units ahead,
    // which hides the rest of the column; depths are scaled by the plane length, 1.1.
    assert!((depth - 4.4 * 1.1).abs() < 1e-4, "depth = {depth}");
    let upper: Vec<f32> = hits
        .iter()
        .filter(|hit| hit.z == 1.0)
        .map(|hit| hit.y)
        .collect();
    assert_eq!(upper.len(), 1);
    assert!(
        (upper[0] - 0.1).abs() < 1e-5,
        "upper wall hit at y = {}",
        upper[0]
    );
}

#[test]
fn a_ray_ends_once_every_story_has_a_wall_in_front() {
    // Both stories have a wall at y = 1, so the upper wall covers the upper story past it.
    let mut placements = two_stories(true);
    placements.push(wall(0.0, 1.0, 6.0, 0));
    placements.push(wall(0.0, 1.0, 6.0, 1));
    placements.push(wall(0.0, 0.0, 6.0, 1));
    let (depth, hits) = middle_ray(&build(6, 2, &placements), 0.0);
    assert!(depth.is_finite());
    // Only the near walls: the farther upper wall at y = 0 is hidden.
    assert!(
        hits.iter().all(|hit| hit.y > 1.0),
        "hits: {:?}",
        hit_ys(&hits)
    );
}

fn hit_ys(hits: &[Sprite]) -> Vec<(f32, f32)> {
    hits.iter().map(|hit| (hit.z, hit.y)).collect()
}

// A model with a 0.2 by 0.2 footprint, `tall` high, standing at x, y, z.
fn place_box(world: &mut World, x: f64, y: f64, z: f64, tall: f64) -> u32 {
    let mesh = world.add_mesh(Mesh {
        positions: vec![-0.1, 0.0, -0.1, 0.1, tall, 0.1],
        triangles: vec![],
        normals: vec![],
        colors: vec![],
    });
    world
        .add_model(Model {
            mesh,
            x,
            y,
            z,
            scale: 1.0,
            height: None,
            angle: 0.0,
            color: [0.8; 3],
            collision: ModelCollision::None,
        })
        .unwrap()
}

// The models the wall raycast finds from (3.5, 4.5) looking north.
fn found_models(world: &World) -> Vec<u32> {
    let width = 40;
    let mut column_depth = vec![0.0; width as usize];
    let mut sprites: SmallVec<[Sprite; 1024]> = SmallVec::new();
    let mut found = Vec::new();
    draw_walls_raycast(
        &player_at(3.5, 4.5, 0.0).position(),
        &mut column_depth,
        width,
        40,
        64,
        world,
        &mut sprites,
        &mut found,
    );
    found.sort_unstable();
    found
}

#[test]
fn past_a_ground_wall_only_models_reaching_out_of_the_ground_story_are_found() {
    // Between the ground wall at y = 1 and the upper wall at y = 0.1.
    for gap in [false, true] {
        let mut world = walls(gap);
        place_box(&mut world, 3.5, 0.5, 0.0, 0.8); // hidden by the ground wall
        let tall = place_box(&mut world, 3.5, 0.5, 0.0, 1.5); // reaches above it
        let upstairs = place_box(&mut world, 3.5, 0.5, 1.0, 0.8);
        // Without a gap the ceiling hides the upper story, so the ray ends at the ground wall.
        let expected = if gap { vec![tall, upstairs] } else { vec![] };
        assert_eq!(found_models(&world), expected, "gap: {gap}");
    }
}

// The middle column's wall and slab-edge hits from (3.5, y) looking north, or south when
// turned, as texture type, height and bottom.
fn wall_hits(world: &World, y: f32, south: bool) -> Vec<(i32, i32, f32)> {
    let width = 41;
    let mut player = player_at(3.5, y, 0.0);
    if south {
        player.rotate(PI);
    }
    let (_, _, _, hits) = raycast_column(
        width / 2,
        &player.position(),
        world,
        width,
        40,
        64,
        false,
        false,
    );
    let mut found: Vec<(i32, i32, f32)> = hits
        .iter()
        .map(|hit| (hit.r#type, hit.height, hit.z))
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

#[test]
fn every_wall_ends_a_slab_thickness_under_its_story_top_with_a_band_where_a_slab_touches_it() {
    // A roofed room over rows 3 to 5, open air over rows 0 to 2, and its north wall at
    // y = 2.9 to 3, in the open-air cells.
    let world = build(
        6,
        1,
        &[
            area(0, 0, 6, 3, true, false, 0),
            area(0, 3, 6, 3, true, true, 0),
            wall(0.0, 2.9, 6.0, 0),
        ],
    );
    let short_wall = (TextureType::WALL as i32, 90, 0.0);
    let edge = (TextureType::ROOF as i32, 10, 1.0 - SLAB_THICKNESS);
    // From inside it ends at the ceiling; from outside the slab's edge shows above it.
    assert_eq!(wall_hits(&world, 4.5, false), vec![short_wall]);
    assert_eq!(wall_hits(&world, 0.5, true), vec![short_wall, edge]);
    // A wall no slab touches is just as tall, with no band.
    let garden = build(
        6,
        1,
        &[area(0, 0, 6, 6, true, false, 0), wall(0.0, 2.9, 6.0, 0)],
    );
    assert_eq!(wall_hits(&garden, 0.5, true), vec![short_wall]);
}

#[test]
fn the_players_story_is_where_the_feet_are() {
    let world = World::new(3, 2);
    assert_eq!(player_at(1.5, 1.5, 0.0).story(&world), 0);
    assert_eq!(player_at(1.5, 1.5, 0.99).story(&world), 0);
    assert_eq!(player_at(1.5, 1.5, 1.0).story(&world), 1);
    // Above the top story, the top story.
    assert_eq!(player_at(1.5, 1.5, 3.5).story(&world), 1);
}

#[test]
fn a_wall_end_past_a_slab_ends_at_its_underside_like_the_rest_of_the_wall() {
    // A roofed room over x 0 to 3, open air beyond, and a wall along y = 2 from x 0 to 3.1:
    // its last tenth sticks out into the open-air cell (3, 2), touching the room's slab
    // only at its end, like the wall stub beside the level's north-east door.
    let world = build(
        6,
        1,
        &[
            area(0, 0, 6, 6, true, false, 0),
            area(0, 0, 3, 6, true, true, 0),
            wall(0.0, 2.0, 3.1, 0),
        ],
    );
    // An even width, so the middle column looks exactly north at the stub's south face.
    let width = 40;
    let position = player_at(3.05, 4.5, 0.0).position();
    let (_, _, _, hits) = raycast_column(width / 2, &position, &world, width, 40, 64, false, false);
    let stub: Vec<i32> = hits
        .iter()
        .filter(|hit| hit.r#type == TextureType::WALL as i32)
        .map(|hit| hit.height)
        .collect();
    assert_eq!(stub, vec![90]);
}

#[test]
fn a_standalone_pillar_is_as_tall_as_every_wall_and_its_top_holds_the_player() {
    // A 0.6 square pillar in open air, from (1.2, 1.2).
    let world = build(
        3,
        1,
        &[Placement::Segment(Segment {
            kind: SegmentKind::Wall,
            direction: Direction::East,
            x: 1.2,
            y: 1.2,
            length: 0.6,
            thickness: 0.6,
            story: 0,
        })],
    );
    let wall_top = 1.0 - SLAB_THICKNESS;
    let mut player = player_at(1.5, 1.5, 1.0);
    player.move_vertical(-0.5, 0.1, &world);
    assert!((player.z() - wall_top).abs() < 1e-6, "z = {}", player.z());
    // Beside it, walking into it at the ground is blocked; above its top it is not.
    let mut below = player_at(1.5, 2.6, 0.0);
    below.walk(0.5, &world);
    assert!(below.y() > 1.8, "walked into the pillar: y = {}", below.y());
    let mut above = player_at(1.5, 2.6, wall_top);
    above.walk(0.5, &world);
    assert!((above.y() - 2.1).abs() < 1e-6, "y = {}", above.y());
}

#[test]
fn plane_masks_say_which_surfaces_each_cell_has() {
    let mut world = build(
        3,
        2,
        &[
            // (0, 0): a floored, ceilinged room with a roof over its upper story.
            area(0, 0, 1, 1, true, true, 0),
            area(0, 0, 1, 1, false, true, 1),
        ],
    );
    // (1, 1): a bare wall on the ground story, with nothing over it.
    let wall = world.add(wall(1.0, 1.0, 1.0, 0)).unwrap();
    let mask = |world: &World, x: usize, y: usize| world.plane_masks()[y * 3 + x];
    let footprint = |plane: u32| 1u64 << (PLANE_FOOTPRINT_BIT + plane);

    // Ground floor, the slab at height 1 and the roof at height 2.
    assert_eq!(mask(&world, 0, 0), 0b111);
    // The wall's bottom on the ground and its bare top under plane 1.
    assert_eq!(mask(&world, 1, 1), footprint(0) | footprint(1));
    assert_eq!(mask(&world, 2, 2), 0);
    assert_eq!(world.planes_used(), 0b111 | footprint(0) | footprint(1));

    // Removing the wall clears its bits.
    assert!(world.remove(wall));
    assert_eq!(mask(&world, 1, 1), 0);
    assert_eq!(world.planes_used(), 0b111);
}
