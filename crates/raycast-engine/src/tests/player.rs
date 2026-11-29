use super::*;

// Facing north (-y) like the game's spawn, with the camera plane along -x.
fn player_at(x: f32, y: f32, z: f32) -> Player {
    Player::new(x, y, z, 0.0, -1.0, -1.1, 0.0)
}

// A 3 by 3 world with one wall along x, from y = 1 to 1.1, across the whole width.
fn walled_world() -> World {
    let mut world = World::new(3, 1);
    world
        .add(Placement::Segment(Segment {
            kind: SegmentKind::Wall,
            direction: Direction::North,
            x: 0.0,
            y: 1.0,
            length: 3.0,
            thickness: 0.1,
            story: 0,
        }))
        .unwrap();
    world
}

#[test]
fn a_new_player_looks_level_and_is_not_hovering() {
    let player = player_at(1.5, 2.5, 0.0);
    assert_eq!(player.pitch(), 0.0);
    assert!(!player.jetpack_active());
    let position = player.position();
    assert_eq!((position.map_x, position.map_y), (1, 2));
    assert_eq!(position.plane_length, 1.1);
}

#[test]
fn walking_stops_at_a_wall() {
    let world = walled_world();
    let mut player = player_at(1.5, 2.5, 0.0);
    // Two units north in frame-sized steps; a step into the wall leaves the player in place.
    for _ in 0..40 {
        player.walk(0.05, &world);
    }
    assert_eq!(player.x(), 1.5);
    assert!(player.y() > 1.1, "walked into the wall: y = {}", player.y());
    assert!(
        player.y() < 1.5,
        "stopped short of the wall: y = {}",
        player.y()
    );
}

#[test]
fn rotating_turns_the_direction_and_camera_plane_together() {
    let mut player = player_at(1.5, 1.5, 0.0);
    player.rotate(PI / 2.0);
    let turned = [
        player.dir_x(),
        player.dir_y(),
        player.plane_x(),
        player.plane_y(),
    ];
    for (actual, expected) in turned.iter().zip([1.0, 0.0, 0.0, -1.1]) {
        assert!((actual - expected).abs() < 1e-5, "got {turned:?}");
    }
}

#[test]
fn flying_hovers_until_landing() {
    let world = World::new(3, 1);
    let mut player = player_at(1.5, 1.5, 0.0);
    player.fly(0.5, 0.1, &world);
    assert!(player.jetpack_active());
    assert_eq!(player.z(), 0.5);
    // Hovering ignores gravity.
    player.move_vertical(0.0, 0.1, &world);
    assert_eq!(player.z(), 0.5);
    // Descending to the ground lands and switches hovering off.
    player.move_vertical(-1.0, 0.1, &world);
    assert_eq!(player.z(), 0.0);
    assert!(!player.jetpack_active());
}

#[test]
fn gravity_pulls_the_feet_down_when_not_hovering() {
    let world = World::new(3, 1);
    let mut player = player_at(1.5, 1.5, 0.3);
    player.move_vertical(0.0, 0.1, &world);
    assert!((player.z() - 0.2).abs() < 1e-6, "z = {}", player.z());
}

#[test]
fn looking_stops_at_the_pitch_limit() {
    let mut player = player_at(1.5, 1.5, 0.0);
    player.look(150.0);
    player.look(150.0);
    assert_eq!(player.pitch(), MAX_PITCH);
    player.look(-500.0);
    assert_eq!(player.pitch(), -MAX_PITCH);
}

#[test]
fn levelling_moves_the_pitch_towards_zero_in_whole_pixels() {
    let mut player = player_at(1.5, 1.5, 0.0);
    player.look(10.5);
    player.level_pitch(2.0);
    assert_eq!(player.pitch(), 8.0);
    // It stops at level rather than overshooting.
    player.look(-11.0);
    player.level_pitch(5.0);
    assert_eq!(player.pitch(), 0.0);
}
