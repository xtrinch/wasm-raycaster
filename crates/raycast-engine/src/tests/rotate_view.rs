use super::*;

fn assert_close(actual: (f32, f32, f32, f32), expected: (f32, f32, f32, f32)) {
    let pairs = [
        (actual.0, expected.0),
        (actual.1, expected.1),
        (actual.2, expected.2),
        (actual.3, expected.3),
    ];
    for (a, e) in pairs {
        assert!(
            (a - e).abs() < 1e-5,
            "got {actual:?}, expected {expected:?}"
        );
    }
}

// The spawn view in gameLoop.ts: facing north (-y) with the camera plane along -x.
const NORTH: (f32, f32, f32, f32) = (0.0, -1.0, -1.1, 0.0);

#[test]
fn a_positive_quarter_turn_rotates_dir_from_minus_y_to_plus_x() {
    // The left arrow passes a positive angle.
    let (dir_x, dir_y, plane_x, plane_y) = NORTH;
    let turned = rotate_view(PI / 2.0, dir_x, dir_y, plane_x, plane_y);
    assert_close(turned, (1.0, 0.0, 0.0, -1.1));
}

#[test]
fn turning_right_undoes_turning_left() {
    let (dir_x, dir_y, plane_x, plane_y) = NORTH;
    let (dir_x, dir_y, plane_x, plane_y) = rotate_view(0.75, dir_x, dir_y, plane_x, plane_y);
    let back = rotate_view(-0.75, dir_x, dir_y, plane_x, plane_y);
    assert_close(back, NORTH);
}
