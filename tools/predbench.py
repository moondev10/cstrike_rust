"""Prediction bench: run our client against a local server with a scripted route and `cl_predlog 1`,
then summarise how far the server put the player from where the client predicted.

    python tools/predbench.py [--addr 127.0.0.1:27015] [--client target/release/cstrike-game.exe]
                              [--cmd "cl_predfix 1"] [--fakelag 60] [--seconds 60] [--out predlog_x.txt]
    python tools/predbench.py --summarise predlog.txt

The route (seconds after entering the game): join a team, buy an AWP, then run, strafe, turn, jump,
bunny hop, duck, walk, shoot, switch weapons (`lastinv`, slot keys) and zoom. `--cmd` adds console
commands (the fix switches); `--fakelag` delays packets so several commands wait for their
acknowledgement, as on a real connection.
"""
import argparse
import math
import os
import re
import shutil
import subprocess
import sys
from collections import Counter

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

CHECK = re.compile(r"^(\S+) CHECK packet seq \d+ ack \d+ pending (\d+) srvtime \S+ err (\S+) .* hp (-?\d+)(?: obs (\d+))?$")
QERR = re.compile(r" qerr (\S+)")
DIFF = re.compile(r"^\s+DIFF(.*)$")
QDIFF = re.compile(r"^\s+QDIFF (.*)$")
# The slowdown after a hit lasts at most 0.5 s (50 commands at 0.01 a command).
AFTER_HIT = 0.6


def route(team, seconds):
    """--hold/--look/--key/--cmd arguments of the scripted run: the 40 s pattern from 12 s on,
    repeated until `seconds`."""
    # Slot keys switch at once; F5 buys the AWP (scoped speeds, a primary to switch from).
    args = ["--key", "SPACE:3", "--key", f"{team}:5", "--key", "5:6", "--cmd", "hud_fastswitch 1",
            "--cmd", "bind F5 awp", "--key", "F5:8"]
    pattern = [
        ("w", 0, 40),
        ("a", 3, 5), ("d", 6, 8), ("a", 9, 9.6), ("d", 10, 10.6),
        ("ctrl", 13, 15), ("ctrl", 16.5, 16.8),
        ("attack", 28, 30), ("attack", 32, 32.2), ("attack", 33, 33.2),
        ("s", 35, 37),
        # Zoom in twice and out again (the AWP is out after the second lastinv).
        ("attack2", 5, 5.05), ("attack2", 6.2, 6.25), ("attack2", 7.4, 7.45),
    ]
    presses = [("q", 1.0), ("q", 3.5), ("3", 9.0), ("1", 11.0), ("q", 23.0), ("q", 25.0)]
    # Single jumps, then a bunny hop (press again each time the player lands, ~0.68 s apart).
    for t in (2, 7.5, 11.5, 14, 18, 18.68, 19.36, 20.04, 20.72, 21.4, 24, 26):
        pattern.append(("space", t, t + 0.08))
    start = 12.0
    while start + 40 <= seconds:
        for key, a, b in pattern:
            args += ["--hold", f"{key}:{start + a:g}:{start + b:g}"]
        for key, a in presses:
            args += ["--key", f"{key}:{start + a:g}"]
        start += 40
    # Mouse-like turning: yaw sweeps, small pitch changes (sparser on long runs, which would pass
    # Windows' 32 K command line otherwise).
    t, yaw, step = 12.0, 0.0, 0.05 if seconds <= 60 else 0.15
    while t < start:
        phase = (t - 12.0) % 40
        yaw += (2.5 * math.sin(t * 0.9) + (6.0 if 18 <= phase < 22 else 0.0)) * step / 0.05
        pitch = 8.0 * math.sin(t * 0.37)
        args += ["--look", f"{t:.2f}:{pitch:.2f}:{yaw % 360:.2f}"]
        t += step
    return args


def summarise(path):
    """Packet checks only (the re-prediction's repeat is skipped). Left out: errors above 64
    units (spawns and teleports, which the engine does not count as prediction errors either),
    checks while dead or spectating and the spawn's own check (health rising). The check that
    first shows a hit (health dropping) is summed up apart, as are the next AFTER_HIT seconds."""
    checks, skipped, pending = 0, 0, []
    errs, qerrs, first_errs, first_qerrs, hit_errs, hit_qerrs = [], [], [], [], [], []
    fields, qfields = Counter(), Counter()
    in_packet, last_hp, hit_at, hits, slowdowns = False, None, None, 0, Counter()
    with open(path, encoding="utf-8", errors="replace") as f:
        for line in f:
            if " SLOWDOWN " in line:
                slowdowns[line.split(" SLOWDOWN ", 1)[1].split(":", 1)[0]] += 1
                continue
            m = CHECK.search(line)
            if m:
                now, err, hp = float(m.group(1)), float(m.group(3)), int(m.group(4))
                spectating = int(m.group(5) or 0) != 0
                first = last_hp is not None and 0 < hp < last_hp and not spectating
                spawned = last_hp is not None and hp > last_hp
                if first:
                    hit_at, hits = now, hits + 1
                last_hp = hp
                in_packet = err <= 64.0 and hp > 0 and not spawned and not spectating
                if not in_packet:
                    skipped += 1
                    continue
                checks += 1
                pending.append(int(m.group(2)))
                errs.append(err)
                q = QERR.search(line)
                qerr = float(q.group(1)) if q else None
                if qerr is not None:
                    qerrs.append(qerr)
                if first:
                    first_errs.append(err)
                    if qerr is not None:
                        first_qerrs.append(qerr)
                elif hit_at is not None and now - hit_at <= AFTER_HIT:
                    hit_errs.append(err)
                    if qerr is not None:
                        hit_qerrs.append(qerr)
                continue
            if " CHECK " in line:
                in_packet = False
                continue
            if not in_packet:
                continue
            d = DIFF.match(line)
            if d:
                for part in d.group(1).split(";"):
                    name = part.strip().split(" ", 1)[0]
                    if name:
                        fields[name] += 1
            q = QDIFF.match(line)
            if q:
                qfields.update(q.group(1).split())
    if not checks:
        print(f"{path}: no CHECK lines")
        return
    def share(xs, t):
        return sum(1 for x in xs if x > t) / len(xs) * 100.0
    def errline(label, es, qs):
        print(f"  {label} err >0.01 {share(es, 0.01):6.2f}%  >0.1 {share(es, 0.1):6.2f}%  >1 {share(es, 1.0):6.2f}%  max {max(es):.3f}  mean {sum(es) / len(es):.4f}"
              + (f" | qerr !=0 {share(qs, 0.0):6.2f}%  >0.1 {share(qs, 0.1):6.2f}%" if qs else ""))
    print(f"{path}: {checks} checks ({skipped} dead/spectating/spawn/teleport left out), pending avg {sum(pending) / len(pending):.2f}, {hits} hits")
    errline("all       ", errs, qerrs)
    if first_errs:
        errline("hit frame ", first_errs, first_qerrs)
    if hit_errs:
        errline("after hit ", hit_errs, hit_qerrs)
    if slowdowns:
        print("  SLOWDOWN notes: " + ", ".join(f"{k} {v}" for k, v in slowdowns.items()))
    print("  DIFF fields: " + (", ".join(f"{k} {v}" for k, v in fields.most_common()) or "none"))
    print("  QDIFF fields (wire precision): " + (", ".join(f"{k} {v}" for k, v in qfields.most_common()) or "none"))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--addr", default="127.0.0.1:27015")
    ap.add_argument("--client", default=os.path.join(ROOT, "target", "release", "cstrike-game.exe"))
    ap.add_argument("--cmd", action="append", default=[])
    ap.add_argument("--fakelag", type=float, default=60.0)
    ap.add_argument("--seconds", type=float, default=56.0)
    ap.add_argument("--team", default="5", help="team menu key: 1 T, 2 CT, 5 auto")
    ap.add_argument("--out", help="copy predlog.txt here")
    ap.add_argument("--summarise", help="only summarise this log")
    args = ap.parse_args()
    if args.summarise:
        summarise(args.summarise)
        return 0
    cmd = [args.client, "play", args.addr, "--size", "640x480", "--quit-after", str(args.seconds),
           "--cmd=cl_predlog 1", f"--cmd=fakelag {args.fakelag:g}"]
    cmd += [f"--cmd={c}" for c in args.cmd]
    cmd += route(args.team, args.seconds)
    env = dict(os.environ, RUST_LOG="warn")
    run = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8", errors="replace", env=env, timeout=args.seconds + 90)
    out = run.stdout + run.stderr
    for line in out.splitlines():
        if "panicked" in line or "Disconnected" in line:
            print("client:", line)
    log = os.path.join(os.path.dirname(args.client), "predlog.txt")
    if not os.path.exists(log):
        print(out[-3000:])
        print("no predlog.txt")
        return 1
    if args.out:
        shutil.copyfile(log, args.out)
        log = args.out
    summarise(log)
    return 0


if __name__ == "__main__":
    sys.exit(main())
