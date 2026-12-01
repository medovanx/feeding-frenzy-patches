r"""Carry on from a saved race in a new room, on this PC.

Usage: python tools/test_resume.py [game folder]   (run tools/patch.py first)

Makes two windowed copies of the patched game in %TEMP%\ffmod-resume, each with a saved
race in its ffmod.ini, as if both had raced before: the host got to stage 4 (index 3)
with 12,345 points and 2 lives, the other player to stage 2 with 777 points and 4 lives.
The host creates a room, the other player joins and clicks Ok, and the host clicks Go
under Saved Race. It checks that:

  - each game reads its saved race, and the host's room offers Saved Race
  - both games start the host's saved stage, each with its own saved score and lives
  - the stage's Continue starts both, both play that stage, and the scores carry on
  - the race is saved again as that stage begins

Screenshots are saved next to the copies. Exit code 0 when every check passes.
"""

from __future__ import annotations

import os
import re
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import test_online as t  # noqa: E402

SAVES = {
    "Host": dict(stage=3, mode=0, lives=2, score=12345, keeper2=2, keeper3=20000, keeper4=0, stageName="Stage 4"),
    "Ann": dict(stage=1, mode=0, lives=4, score=777, keeper2=2, keeper3=6000, keeper4=0, stageName="Stage 2"),
}


def main(folder: str) -> int:
    base = os.path.join(os.environ.get("TEMP", "."), "ffmod-resume")
    t.close_leftovers(base)
    dirs = {n: os.path.join(base, n.lower()) for n in SAVES}
    for i, (n, save) in enumerate(SAVES.items()):
        t.make_copy(folder, dirs[n], 0 if i == 0 else 870, 40)
        with open(os.path.join(dirs[n], "ffmod.ini"), "w") as f:
            f.write("[race]\n" + "".join(f"{k}={v}\n" for k, v in save.items()))
    logs = {n: (lambda d=dirs[n]: t.read_log(d)) for n in SAVES}
    procs = {"Host": t.start(dirs["Host"], "host", "Host", players=2, how="onlineGoSaved")}
    time.sleep(3)
    procs["Ann"] = t.start(dirs["Ann"], "join", "Ann")
    results = []

    def check(name: str, ok: bool) -> None:
        results.append((name, ok))
        print(("PASS " if ok else "FAIL ") + name, flush=True)

    def both(cond, timeout: float) -> bool:
        return t.wait_for(lambda: all(cond(logs[n]()) for n in SAVES), timeout)

    try:
        check("each game reads its saved race",
              t.wait_for(lambda: "saved race: mode 0, stage 3 (Stage 4), score 12345, lives 2" in logs["Host"]()
                         and "saved race: mode 0, stage 1 (Stage 2), score 777, lives 4" in logs["Ann"](), 40))
        check("the host's room offers Saved Race",
              t.wait_for(lambda: "screen: config\\onlineLobbyHostSaved.xml" in logs["Host"](), 30))
        if t.wait_for(lambda: "auto: everyone is ready" in logs["Host"](), 40):
            time.sleep(1)
            t.screenshot(procs["Host"].pid, os.path.join(base, "lobby-saved.png"))
            t.screenshot(procs["Ann"].pid, os.path.join(base, "lobby-ann.png"))
        check("both start the host's saved stage, each with their own score and lives",
              t.wait_for(lambda: "resumed race: mode 0, stage 3, score 12345, lives 2" in logs["Host"]()
                         and "resumed race: mode 0, stage 3, score 777, lives 4" in logs["Ann"](), 40))
        def stage_played(l: str) -> str:
            rest = l.split("resumed race")[-1]
            return rest.split("playing: ")[1].splitlines()[0] if "playing: " in rest else ""

        check("Continue starts both, and both play the same stage",
              both(lambda l: stage_played(l) != "", 40)
              and stage_played(logs["Host"]()) == stage_played(logs["Ann"]())
              and "stage action: stageStart (from another player)" in logs["Ann"]())

        def score_line(l: str) -> str:
            return next((x for x in l.splitlines() if "scores: mine" in x), "")

        check("the scores carry on from the saved race",
              # Saved 12,345 and 777; a fish may have eaten a little by the time the line is logged.
              t.wait_for(lambda: re.search(r"scores: mine 12[3-9]\d\d, Ann 7\d\d\b", score_line(logs["Host"]())) is not None
                         and re.search(r"scores: mine 7\d\d, Host 12[3-9]\d\d\b", score_line(logs["Ann"]())) is not None, 30))
        check("the race is saved again as the resumed stage begins",
              both(lambda l: "saved race: mode 0, stage 3 (" in l.split("resumed race")[-1], 15))
        time.sleep(1)
        for n in SAVES:
            t.screenshot(procs[n].pid, os.path.join(base, f"race-{n.lower()}.png"))
        print("screenshots in", base)
    finally:
        for p in procs.values():
            p.kill()
    failed = [n for n, ok in results if not ok]
    if failed:
        for n in SAVES:
            print(f"\n{n} log:\n" + t.read_log(dirs[n])[-2500:])
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(t.game_dir(sys.argv[1:])))
