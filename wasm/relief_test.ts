import { buildReliefTiles } from "./relief.ts";

function assert(condition: boolean, message: string): void {
  if (!condition) throw new Error(message);
}

Deno.test("ADR 0090 I2: relief tile halos and triangles cover one mesh", () => {
  const whole = buildReliefTiles(5, 4, 5);
  const split = buildReliefTiles(5, 4, 4);
  const triangles = (tiles: ReturnType<typeof buildReliefTiles>) => {
    return tiles.flatMap((tile) => {
      const points = Array.from(
        tile.indices,
        (i) => [tile.x + i % tile.width, tile.y + Math.floor(i / tile.width)],
      );
      const triples = [];
      for (let i = 0; i < points.length; i += 3) {
        triples.push(JSON.stringify(points.slice(i, i + 3)));
      }
      return triples;
    }).sort();
  };
  assert(
    whole.length === 1 && split.length === 6,
    "must split the 5 by 4 page",
  );
  assert(
    split.every((t) => t.width <= 4 && t.height <= 4),
    "size includes halos",
  );
  assert(
    split[1].x === 1 && split[1].width === 4,
    "horizontal neighboring pixels",
  );
  assert(
    split[3].y === 1 && split[3].height === 3,
    "vertical neighboring pixels",
  );
  const complete = triangles(whole);
  const tiled = triangles(split);
  assert(
    complete.length === 24 && new Set(tiled).size === 24,
    "unique triangles",
  );
  assert(
    JSON.stringify(complete) === JSON.stringify(tiled),
    "same triangle set",
  );
  assert(tiled.includes("[[0,0],[1,0],[1,1]]"), "first diagonal half");
  assert(tiled.includes("[[0,0],[1,1],[0,1]]"), "second diagonal half");
});

Deno.test("ADR 0090 I2: a one-column height map keeps its pixel centers", () => {
  const tiles = buildReliefTiles(1, 5, 3);
  assert(tiles.every((t) => t.width === 1 && t.height <= 3), "edge and limit");
  assert(
    tiles.reduce((count, t) => count + t.indices.length, 0) === 5,
    "one point per row",
  );
});
