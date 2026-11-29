// Temporary benchmark: average render pass times over the fixture level, natively.
// Usage: cargo run --release --example bench_stories [two]
use raycast_engine::*;
use std::f32::consts::PI;
use std::time::Instant;

const WIDTH: i32 = 1254;
const HEIGHT: i32 = 627;
const FRAMES: usize = 300;

fn checker(width: i32, height: i32, square: i32, a: [u8; 4], b: [u8; 4]) -> Vec<u8> {
    (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .flat_map(|(x, y)| {
            if (x / square + y / square) % 2 == 0 {
                a
            } else {
                b
            }
        })
        .collect()
}

fn main() {
    let ten = std::env::args().any(|arg| arg == "ten");
    let two = ten || std::env::args().any(|arg| arg == "two");
    let stories = if ten {
        10
    } else if two {
        2
    } else {
        1
    };
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("../src/tests/fixtures/level.json")).unwrap();
    let size = fixture["size"].as_u64().unwrap() as usize;
    let mut world = World::new(size, stories);
    let mut placements: Vec<serde_json::Value> = fixture["placements"].as_array().unwrap().clone();
    if two {
        placements.extend(serde_json::from_str::<Vec<serde_json::Value>>(UPPER_STORY).unwrap());
    }
    if ten {
        // Stack the upper room into a tower: stories 2 to 9 copy story 1, without the gap.
        let upper: Vec<serde_json::Value> = serde_json::from_str(UPPER_STORY).unwrap();
        for story in 2..10 {
            for placement in &upper {
                let mut placement = placement.clone();
                let is_gap = placement["type"] == "area" && placement["x"] == 3;
                if placement.get("story").is_none() && placement["type"] != "sprite" || is_gap {
                    continue;
                }
                if placement["type"] == "sprite" {
                    placement["z"] = serde_json::json!(story);
                } else {
                    placement["story"] = serde_json::json!(story);
                }
                placements.push(placement);
            }
        }
    }
    for placement in placements {
        let placement: Placement = serde_json::from_value(placement).unwrap();
        world.add(placement).unwrap();
    }

    let mut textures = TextureMap::new();
    let mut meta = TextureMetaMap::new();
    for kind in 1..=13 {
        let angles = if kind == 11 { 8 } else { 1 };
        let data = checker(64, 64, 8, [200, 180, 160, 255], [90, 80, 70, 120]);
        for angle in 0..angles {
            textures.insert(kind, angle, &data);
        }
        meta.insert(kind, 64, 64, angles as u32);
    }
    let sky = checker(256, 128, 16, [120, 160, 230, 255], [100, 140, 220, 255]);
    let mut background = Background::new();
    background.set(&sky, 256, 128, WIDTH, HEIGHT);

    let pixels = (WIDTH * HEIGHT) as usize;
    let mut image = vec![0u8; pixels * 4];
    let mut column_depth = vec![0.0f32; WIDTH as usize];
    let mut depth = vec![0.0f32; pixels];
    let start = Instant::now();
    let clock = || start.elapsed().as_secs_f64() * 1000.0;

    let mut views: Vec<(String, Player)> = Vec::new();
    for turn in 0..4 {
        let mut player = Player::new(4.0, 4.0, 0.0, 0.0, -1.0, -1.1, 0.0);
        player.rotate(turn as f32 * PI / 2.0);
        views.push((format!("ground turn {turn}"), player));
    }
    if two {
        for turn in 0..4 {
            let mut player = Player::new(4.5, 3.5, 1.2, 0.0, -1.0, -1.1, 0.0);
            player.rotate(turn as f32 * PI / 2.0);
            views.push((format!("upper turn {turn}"), player));
        }
    }
    if ten {
        views.clear();
        for turn in 0..4 {
            let mut player = Player::new(4.0, 4.0, 0.0, 0.0, -1.0, -1.1, 0.0);
            player.rotate(turn as f32 * PI / 2.0);
            views.push((format!("ground turn {turn}"), player));
        }
        views.push((
            "outside:".to_string(),
            Player::new(6.5, 12.5, 0.0, 0.0, -1.0, -1.1, 0.0),
        ));
        let mut lookup = Player::new(6.5, 12.5, 0.0, 0.0, -1.0, -1.1, 0.0);
        lookup.look(150.0);
        views.push(("lookup:".to_string(), lookup));
        for turn in 0..4 {
            let mut player = Player::new(4.5, 4.5, 5.0, 0.0, -1.0, -1.1, 0.0);
            player.rotate(turn as f32 * PI / 2.0);
            views.push((format!("mid turn {turn}"), player));
        }
        let mut above = Player::new(6.5, 12.5, 10.3, 0.0, -1.0, -1.1, 0.0);
        above.look(-150.0);
        views.push(("above:".to_string(), above));
    } else if two {
        // Outside, south of the building, facing it.
        views.push((
            "outside".to_string(),
            Player::new(6.5, 12.5, 0.0, 0.0, -1.0, -1.1, 0.0),
        ));
        // Flying above both stories, looking down at the roofs.
        let mut above = Player::new(6.5, 12.5, 2.3, 0.0, -1.0, -1.1, 0.0);
        above.look(-150.0);
        views.push(("above roofs".to_string(), above));
    }
    for (name, player) in &views {
        let position = player.position();
        let mut totals = [0.0f64; RENDER_PASS_COUNT];
        for frame in 0..FRAMES + 30 {
            let mut pass_times = [0.0f32; RENDER_PASS_COUNT];
            render(
                &position,
                &world,
                &mut image,
                &mut column_depth,
                &mut depth,
                &mut pass_times,
                WIDTH,
                HEIGHT,
                15,
                40,
                0,
                &background,
                &textures,
                &meta,
                clock,
            );
            if frame >= 30 {
                for pass in 0..RENDER_PASS_COUNT {
                    totals[pass] += pass_times[pass] as f64;
                }
            }
        }
        let means: Vec<String> = totals
            .iter()
            .map(|total| format!("{:5.2}", total / FRAMES as f64))
            .collect();
        println!(
            "{name}: sky floors walls meshes sprites = {}",
            means.join(" ")
        );
    }
}

// The upper story added in level.ts.
const UPPER_STORY: &str = r#"[
  {"type":"area","x":3,"y":3,"w":2,"h":1,"floor":true},
  {"type":"area","x":2,"y":2,"w":6,"h":5,"floor":true,"ceiling":true,"story":1},
  {"type":"area","x":3,"y":3,"w":2,"h":1,"ceiling":true,"story":1},
  {"type":"segment","kind":"wall","x":2,"y":2,"direction":"north","length":2,"thickness":0.1,"story":1},
  {"type":"segment","kind":"window","x":4,"y":2,"direction":"north","length":1,"thickness":0,"story":1},
  {"type":"segment","kind":"wall","x":5,"y":2,"direction":"north","length":3,"thickness":0.1,"story":1},
  {"type":"segment","kind":"wall","x":2,"y":6.9,"direction":"north","length":3,"thickness":0.1,"story":1},
  {"type":"segment","kind":"window","x":5,"y":6.9,"direction":"north","length":1,"thickness":0.1,"story":1},
  {"type":"segment","kind":"wall","x":6,"y":6.9,"direction":"north","length":2,"thickness":0.1,"story":1},
  {"type":"segment","kind":"wall","x":2,"y":2,"direction":"east","length":2,"thickness":0.1,"story":1},
  {"type":"segment","kind":"window","x":2,"y":4,"direction":"east","length":2,"thickness":0,"story":1},
  {"type":"segment","kind":"wall","x":2,"y":6,"direction":"east","length":1,"thickness":0.1,"story":1},
  {"type":"segment","kind":"wall","x":7.9,"y":2,"direction":"east","length":2,"thickness":0.1,"story":1},
  {"type":"segment","kind":"door","x":7.9,"y":4,"direction":"east","length":1,"thickness":0.1,"story":1},
  {"type":"segment","kind":"wall","x":7.9,"y":5,"direction":"east","length":2,"thickness":0.1,"story":1},
  {"type":"sprite","x":3,"y":5,"z":1,"height":0.7,"texture":7,"angle":0}
]"#;
