import { makeAutoObservable } from "mobx";
import { WasmPlayer, WasmWorld } from "../../../wasm";
import knifeHand from "../../assets/knife_hand.png";
import { Bitmap } from "./bitmap";
import { ControlStates } from "./controls";
import { GridMap } from "./gridMap";

// A copy of the player's state for the HUD and minimap; Rust's player owns the real one.
export interface Position {
  x: number; // pos x of player
  y: number; // pos y of player
  z: number; // Feet height in world units; ground is 0, wall tops are 1.
  dir_x: number; // x component of direction vector
  dir_y: number; // y component of direction vector
  plane_x: number; // x component of camera plane
  plane_y: number; // y component of camera plane
  pitch: number;
  jetpack_active: boolean; // hovering after G/H until landing
  story: number; // the story the feet are in, as Rust's player reports it
}

export class Player {
  public weapon: Bitmap;
  public paces: number;
  // Rust keeps the position, view, pitch and hover state and applies collision to every move;
  // render reads it directly.
  public wasmPlayer: WasmPlayer;
  // Refreshed from wasmPlayer after each update, for display.
  public position: Position;

  constructor(
    x: number,
    y: number,
    z: number,
    dir_x: number,
    dir_y: number,
    plane_x: number,
    plane_y: number,
    world: WasmWorld
  ) {
    this.wasmPlayer = new WasmPlayer(x, y, z, dir_x, dir_y, plane_x, plane_y);
    this.position = this.readPosition(world);
    this.weapon = new Bitmap(knifeHand, 319, 320);
    this.paces = 0;

    makeAutoObservable(this, { wasmPlayer: false });
  }

  private readPosition = (world: WasmWorld): Position => {
    const p = this.wasmPlayer;
    return {
      x: p.x,
      y: p.y,
      z: p.z,
      dir_x: p.dir_x,
      dir_y: p.dir_y,
      plane_x: p.plane_x,
      plane_y: p.plane_y,
      pitch: p.pitch,
      jetpack_active: p.jetpack_active,
      story: p.story(world),
    };
  };

  private updateHeight = (controls: ControlStates, world: WasmWorld, frameTime: number) => {
    const fall = frameTime / 6; // Gravity lowers feet by 1/6 world unit per second.
    if (controls.jetpackUp || controls.jetpackDown) {
      // Opposite flight keys cancel; releasing both keeps hovering active.
      const direction = Number(controls.jetpackUp) - Number(controls.jetpackDown);
      // Flight travels one world unit per second.
      this.wasmPlayer.fly(direction * frameTime, fall, world);
    } else if (!this.wasmPlayer.jetpack_active && controls.jumpDown) {
      // D/F move at 2/3 world unit per second, independent of canvas size.
      this.wasmPlayer.moveVertical((-2 / 3) * frameTime, fall, world);
    } else if (!this.wasmPlayer.jetpack_active && controls.jumpUp) {
      this.wasmPlayer.moveVertical((2 / 3) * frameTime, fall, world);
    } else {
      this.wasmPlayer.moveVertical(0, fall, world);
    }
  };

  public update = (controls: ControlStates, map: GridMap, frameTime: number) => {
    // The arrows turn at 0.8π rad/s. Positive angles (radians) turn left.
    if (controls.left) this.wasmPlayer.rotate(0.8 * Math.PI * frameTime);
    else if (controls.right) this.wasmPlayer.rotate(-0.8 * Math.PI * frameTime);

    // Rust stops the move at walls, windows and colliding models, and climbs steps.
    if (controls.forward) this.wasmPlayer.walk(3 * frameTime, map.world);
    else if (controls.backward) this.wasmPlayer.walk(-3 * frameTime, map.world);

    this.updateHeight(controls, map.world, frameTime);

    if (controls.lookDown) this.wasmPlayer.look(-Math.floor(400 * frameTime)); // look down
    else if (controls.lookUp) this.wasmPlayer.look(400 * frameTime); // look up
    this.wasmPlayer.levelPitch(100 * frameTime);

    this.position = this.readPosition(map.world);
  };
}
