import assert from "node:assert/strict";
import { test } from "node:test";
import { nextRoll, rollDelay, ROLL_REST_MS, ROLL_STEP_MS, START, type Roll } from "./helpRoll.ts";

test("ikon Bantuan bergulir 3 putaran tiap 2 detik, lalu tanda tanya 1 menit, lalu bergulir lagi", () => {
  const seen: [Roll, number][] = [];
  let roll = START;
  for (let i = 0; i < 9; i += 1) {
    seen.push([roll, rollDelay(roll)]);
    roll = nextRoll(roll, 2);
  }
  assert.deepEqual(seen, [
    [{ index: 0, resting: false }, ROLL_STEP_MS],
    [{ index: 1, resting: false }, ROLL_STEP_MS],
    [{ index: 2, resting: false }, ROLL_STEP_MS],
    [{ index: 3, resting: false }, ROLL_STEP_MS],
    [{ index: 4, resting: false }, ROLL_STEP_MS],
    [{ index: 5, resting: false }, ROLL_STEP_MS],
    // Ujung pita: ikon pertama lagi, lalu berganti ke tanda tanya dan kembali ke awal pita.
    [{ index: 6, resting: false }, ROLL_STEP_MS],
    [{ index: 0, resting: true }, ROLL_REST_MS],
    [{ index: 0, resting: false }, ROLL_STEP_MS],
  ]);
});
