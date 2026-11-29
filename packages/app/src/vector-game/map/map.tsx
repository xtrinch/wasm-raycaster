import { observer } from "mobx-react-lite";
import { useContext } from "react";
import { TIMED_PASS_NAMES } from "../game/gameLoop";
import { GameContext } from "../state/gameContext";
import MapDetail from "./mapDetail";
import MapPerson from "./mapPerson";

const Map = () => {
  const gameContext = useContext(GameContext);

  const world = gameContext.gameLoop?.map?.world;
  const size = gameContext.gameLoop?.map?.size;
  const playerPosition = gameContext.gameLoop?.player?.position;
  // The story the player's feet are in; story k runs from height k to k + 1.
  const story =
    world && playerPosition ? Math.min(Math.max(Math.floor(playerPosition.z), 0), world.stories - 1) : 0;
  // A fresh copy each render, so runtime edits to the world show on the minimap.
  const map = world?.grid(story);
  const fps = gameContext.gameLoop?.fps;
  const minFps = gameContext.gameLoop?.getMinFPS();
  const passTimes = gameContext.gameLoop?.passTimes ?? [];

  if (!map || !playerPosition || !size) {
    return <></>;
  }
  return (
    <div
      className="absolute bottom-0 left-0 min-w-[100px]"
      style={{ width: size * 4 }}
    >
      <div className="text-white">{fps} FPS</div>
      <div className="text-white">{minFps} min FPS</div>
      <div className="text-white">story {story}</div>
      {passTimes.map((time, pass) => (
        <div key={TIMED_PASS_NAMES[pass]} className="text-white whitespace-nowrap">
          {TIMED_PASS_NAMES[pass]} {time.toFixed(2)} ms
        </div>
      ))}
      {/* A green dot while the jetpack is on; the row keeps its space so the map does not move. */}
      <div className="h-[12px] flex items-center">
        {playerPosition.jetpack_active && (
          <div className="w-[8px] h-[8px] rounded-full bg-green-500" title="jetpack on" />
        )}
      </div>
      <MapPerson playerPosition={{ ...playerPosition }} size={size} />
      <MapDetail map={map} size={size} />
    </div>
  );
};

export default observer(Map);
