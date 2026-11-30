use super::*;

// One frame of the game at 100 updates a second: walking at 3 units/s, gravity 1/6 unit/s.
const FRAME_WALK: f32 = 0.03;
const FRAME_FALL: f32 = 0.01 / 6.0;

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

fn stairs(from: (f64, f64), to: (f64, f64), up: Compass, story: usize) -> Stairs {
    Stairs {
        from: Point {
            x: from.0,
            y: from.1,
        },
        to: Point { x: to.0, y: to.1 },
        up,
        story,
        color: [0.6; 3],
    }
}

// Two stories indoors over an 8 by 8 grid; with a gap, cells (2, 3) and (3, 3) have no slab
// between them, like the level's gap over the stairs.
fn two_stories(gap: bool) -> World {
    let mut world = World::new(8, 2);
    world.add(area(0, 0, 8, 8, true, true, 0)).unwrap();
    world.add(area(0, 0, 8, 8, true, true, 1)).unwrap();
    if gap {
        world.add(area(2, 3, 2, 1, true, false, 0)).unwrap();
        world.add(area(2, 3, 2, 1, false, true, 1)).unwrap();
    }
    world
}

// The level's stairs, scaled down: from (2, 3) to (4, 3.8), climbing east through the gap to
// the upper floor at x = 4. Twenty steps of 0.05.
fn level_stairs() -> Stairs {
    stairs((2.0, 3.0), (4.0, 3.8), Compass::East, 0)
}

fn facing_east(x: f32, y: f32, z: f32) -> Player {
    Player::new(x, y, z, 1.0, 0.0, 0.0, 1.1)
}

fn facing_west(x: f32, y: f32, z: f32) -> Player {
    Player::new(x, y, z, -1.0, 0.0, 0.0, -1.1)
}

// Walks frame by frame, as player.ts does, until done or 400 frames; returns the feet height
// after every frame.
fn walk_frames(
    player: &mut Player,
    world: &World,
    distance: f32,
    done: impl Fn(&Player) -> bool,
) -> Vec<f32> {
    let mut heights = Vec::new();
    for _ in 0..400 {
        if done(player) {
            break;
        }
        player.walk(distance, world);
        player.move_vertical(0.0, FRAME_FALL, world);
        heights.push(player.z());
    }
    heights
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

#[test]
fn stairs_are_a_model_with_one_box_per_step() {
    let mut world = two_stories(true);
    let id = world.add(Placement::Stairs(level_stairs())).unwrap();
    assert_eq!(world.models_at(&(2, 3)), &[id]);
    assert_eq!(world.models_at(&(3, 3)), &[id]);
    assert_eq!(world.model_heights(id), Some((0.0, 1.0)));

    let mut boxes = world.solids().boxes_in((2, 3), (3, 3));
    boxes.sort_by(|a, b| a.min_x.total_cmp(&b.min_x));
    assert_eq!(boxes.len(), 20);
    for (step, b) in boxes.iter().enumerate() {
        let x = 2.0 + step as f32 * 0.1;
        assert!(
            close(b.min_x, x) && close(b.max_x, x + 0.1),
            "step {step}: {b:?}"
        );
        assert!(
            close(b.min_y, 3.0) && close(b.max_y, 3.8),
            "step {step}: {b:?}"
        );
        assert!(close(b.bottom, 0.0), "step {step}: {b:?}");
        assert!(close(b.top, (step + 1) as f32 / 20.0), "step {step}: {b:?}");
    }
    // Per step a tread, a riser and two sides; the top step's back and the bottom.
    let triangles = world.model_triangles(id).unwrap();
    assert_eq!(triangles.len() / MESH_TRIANGLE_STRIDE, 20 * 8 + 2 + 2);
}

#[test]
fn stairs_climb_towards_up() {
    // Each direction with a test for a box touching the footprint's side towards it.
    let cases: [(Compass, fn(&CollisionBox) -> bool); 4] = [
        (Compass::East, |b| close(b.max_x, 4.0)),
        (Compass::West, |b| close(b.min_x, 2.0)),
        (Compass::South, |b| close(b.max_y, 4.0)),
        (Compass::North, |b| close(b.min_y, 2.0)),
    ];
    for (up, top_side) in cases {
        let mut world = World::new(8, 1);
        world
            .add(Placement::Stairs(stairs((4.0, 4.0), (2.0, 2.0), up, 0)))
            .unwrap();
        let boxes = world.solids().boxes_in((2, 2), (3, 3));
        assert_eq!(boxes.len(), 20, "{up:?}");
        let top = boxes.iter().find(|b| close(b.top, 1.0)).unwrap();
        assert!(top_side(top), "{up:?}: {top:?}");
        let bottom = boxes.iter().find(|b| close(b.top, 0.05)).unwrap();
        assert!(!top_side(bottom), "{up:?}: {bottom:?}");
    }
}

#[test]
fn stairs_stand_on_their_storys_floor() {
    let mut world = World::new(8, 2);
    let id = world
        .add(Placement::Stairs(stairs(
            (2.0, 2.0),
            (4.0, 3.0),
            Compass::East,
            1,
        )))
        .unwrap();
    assert_eq!(world.model_heights(id), Some((1.0, 2.0)));
    let boxes = world.solids().boxes_in((2, 2), (3, 2));
    assert!(boxes.iter().all(|b| close(b.bottom, 1.0)));
    assert!(boxes.iter().any(|b| close(b.top, 2.0)));
}

#[test]
fn stairs_that_do_not_fit_are_rejected_and_change_nothing() {
    let mut world = World::new(8, 2);
    let rejected = [
        (
            stairs((2.05, 3.0), (4.0, 4.0), Compass::East, 0),
            "stairs from (2.05, 3) corner 2.05 is not a multiple of 0.1",
        ),
        (
            stairs((6.0, 3.0), (9.0, 4.0), Compass::East, 0),
            "stairs from (6, 3) reaches cell (8, 3) outside the 8x8 grid",
        ),
        (
            stairs((2.0, 3.0), (4.0, 4.0), Compass::East, 2),
            "stairs from (2, 3) is on story 2, but the world has 2 stories",
        ),
        (
            stairs((2.0, 3.0), (2.0, 4.0), Compass::East, 0),
            "stairs from (2, 3) need a footprint with an area",
        ),
        (
            stairs((2.0, 3.0), (2.5, 4.0), Compass::East, 0),
            "stairs from (2, 3) have 5 steps of 0.200; steps are at most 0.1 high, so the run \
             needs at least 10 steps (a length of 1)",
        ),
    ];
    for (placement, error) in rejected {
        assert_eq!(
            world.add(Placement::Stairs(placement)),
            Err(error.to_string())
        );
    }
    // A run of one cell is the steepest allowed: ten steps of 0.1.
    let id = world
        .add(Placement::Stairs(stairs(
            (2.0, 3.0),
            (3.0, 4.0),
            Compass::North,
            0,
        )))
        .unwrap();
    assert_eq!(world.solids().boxes_in((0, 0), (7, 7)).len(), 10);
    assert!(world.remove(id));
    assert!(world.solids().boxes_in((0, 0), (7, 7)).is_empty());
    assert!(!world.occupied(&(2, 3)));
}

#[test]
fn walking_up_the_stairs_reaches_the_upper_floor() {
    let mut world = two_stories(true);
    world.add(Placement::Stairs(level_stairs())).unwrap();
    let mut player = facing_east(1.5, 3.4, 0.0);
    let heights = walk_frames(&mut player, &world, FRAME_WALK, |p| p.x() > 4.6);
    assert!(player.x() > 4.6, "stopped at x = {}", player.x());
    assert_eq!(player.z(), 1.0);
    assert_eq!(player.story(&world), 1);
    // The feet rise one step at a time and never drop back.
    for pair in heights.windows(2) {
        assert!(pair[1] >= pair[0], "{heights:?}");
        assert!(pair[1] - pair[0] <= STEP_UP + 1e-5, "{heights:?}");
    }
}

#[test]
fn walking_down_the_stairs_keeps_the_feet_on_the_steps() {
    let mut world = two_stories(true);
    world.add(Placement::Stairs(level_stairs())).unwrap();
    let mut player = facing_west(4.6, 3.4, 1.0);
    let heights = walk_frames(&mut player, &world, FRAME_WALK, |p| p.x() < 1.5);
    assert!(player.x() < 1.5, "stopped at x = {}", player.x());
    assert_eq!(player.z(), 0.0);
    // Without following the steps down, gravity would leave the feet up to a step above them
    // for a third of a second per step.
    for pair in heights.windows(2) {
        assert!(pair[1] <= pair[0], "{heights:?}");
    }
    assert!(heights.len() < 120, "took {} frames", heights.len());
}

#[test]
fn the_side_of_the_stairs_blocks_walking() {
    let mut world = two_stories(true);
    world.add(Placement::Stairs(level_stairs())).unwrap();
    // Facing north (-y) at the stairs' middle, towards their side at y = 3.8.
    let mut player = Player::new(3.0, 4.5, 0.0, 0.0, -1.0, -1.1, 0.0);
    walk_frames(&mut player, &world, FRAME_WALK, |_| false);
    assert!(
        player.y() >= 4.0 - 1e-5,
        "walked into the stairs: y = {}",
        player.y()
    );
    assert_eq!(player.z(), 0.0);
}

#[test]
fn a_low_ceiling_stops_the_climb() {
    // No gap: the ground story's ceiling, at 0.9, covers the stairs.
    let mut world = two_stories(false);
    world.add(Placement::Stairs(level_stairs())).unwrap();
    let mut player = facing_east(1.5, 3.4, 0.0);
    walk_frames(&mut player, &world, FRAME_WALK, |_| false);
    let highest = 1.0 - SLAB_THICKNESS - EYE_HEIGHT - 0.01;
    assert!(player.z() > highest - 0.05, "z = {}", player.z());
    assert!(player.z() <= highest + 1e-5, "z = {}", player.z());
    assert!(player.x() < 3.0, "x = {}", player.x());
}

#[test]
fn one_long_step_climbs_one_step_at_a_time() {
    let mut world = two_stories(true);
    world.add(Placement::Stairs(level_stairs())).unwrap();
    // A slow frame's step of 0.6 from just before the stairs.
    let mut player = facing_east(1.7, 3.4, 0.0);
    player.walk(0.6, &world);
    assert!(close(player.x(), 2.3), "x = {}", player.x());
    // The player's radius reaches the step from 2.4 to 2.5, the fifth.
    assert!(close(player.z(), 0.25), "z = {}", player.z());
}

#[test]
fn flying_down_onto_the_stairs_lands_on_a_step() {
    let mut world = two_stories(true);
    world.add(Placement::Stairs(level_stairs())).unwrap();
    let mut player = facing_east(3.05, 3.4, 0.9);
    player.fly(-1.0, FRAME_FALL, &world);
    // Within the player's radius the highest step is the thirteenth, from 3.2 to 3.3.
    assert!(close(player.z(), 0.65), "z = {}", player.z());
    assert!(!player.jetpack_active());
}

#[test]
fn hovering_feet_do_not_follow_the_steps_down() {
    let mut world = two_stories(true);
    world.add(Placement::Stairs(level_stairs())).unwrap();
    let mut player = facing_west(4.6, 3.4, 1.0);
    player.fly(0.0, FRAME_FALL, &world);
    player.walk(1.0, &world);
    assert_eq!(player.z(), 1.0);
    assert!(player.jetpack_active());
}

#[test]
fn surface_collision_follows_a_models_top() {
    // Two flat tops side by side, 0.3 and 0.6 high, over a bottom at 0.
    let flat = |x0: f64, x1: f64, z: f64, normal: f64| {
        (
            [[x0, 1.0, z], [x1, 1.0, z], [x1, 2.0, z], [x0, 2.0, z]],
            [0.0, 0.0, normal],
        )
    };
    let mesh = mesh_from_quads(&[
        flat(1.0, 2.0, 0.0, -1.0),
        flat(1.0, 1.5, 0.3, 1.0),
        flat(1.5, 2.0, 0.6, 1.0),
    ]);
    let mut world = World::new(4, 1);
    let mesh = world.add_mesh(mesh);
    world
        .add_model(Model {
            mesh,
            x: 1.5,
            y: 1.5,
            z: 0.0,
            scale: 1.0,
            height: None,
            angle: 0.0,
            color: [0.8; 3],
            collision: ModelCollision::Surface,
        })
        .unwrap();
    let mut boxes = world.solids().boxes_in((1, 1), (1, 1));
    boxes.sort_by(|a, b| a.min_x.total_cmp(&b.min_x));
    assert_eq!(boxes.len(), 2, "{boxes:?}");
    let ([low, high], expected) = ([boxes[0], boxes[1]], [(1.0, 1.5, 0.3), (1.5, 2.0, 0.6)]);
    for (b, (min_x, max_x, top)) in [low, high].iter().zip(expected) {
        assert!(close(b.min_x, min_x) && close(b.max_x, max_x), "{b:?}");
        assert!(close(b.min_y, 1.0) && close(b.max_y, 2.0), "{b:?}");
        assert!(close(b.top, top) && close(b.bottom, 0.0), "{b:?}");
    }
}
