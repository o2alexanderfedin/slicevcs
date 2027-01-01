#!/usr/bin/env python3
"""Linux foreground supervisor for the two existing SliceVCS mirror workers.

No destination, transport, credentials, service installation or policy changes.
Only explicitly configured workers can publish; native commits never wait here.
"""
import argparse
import ctypes
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import time

POLL = 0.1
RESTART_MAX = 30.0
STABLE_AFTER = 30.0
STOP_GRACE = 5.0


def emit(worker, event, **fields):
    print(json.dumps(dict(worker=worker, event=event, **fields)), file=sys.stderr, flush=True)


def become_subreaper():
    # Linux: own reparented helper/Git descendants, even from a nested
    # process group, so stopping a worker cannot leave a push still running.
    libc = ctypes.CDLL(None, use_errno=True)
    if libc.prctl(36, 1, 0, 0, 0) != 0:  # PR_SET_CHILD_SUBREAPER
        raise OSError(ctypes.get_errno(), "cannot establish mirror child ownership")


def direct_children():
    path = Path(f"/proc/self/task/{os.getpid()}/children")
    return [int(pid) for pid in path.read_text().split()]


def signal_group(pid, sig):
    try:
        os.killpg(pid, sig)
    except ProcessLookupError:
        pass


def no_children():
    # Only call when all tracked Popen children are reaped. Unlike the
    # procfs children listing, waitpid proves no remaining waitable child.
    while True:
        try:
            pid, _ = os.waitpid(-1, os.WNOHANG)
            if pid == 0:
                return False
        except ChildProcessError:
            return True


def reap_adopted(live):
    """Kill/reap only adopted direct children, not any other host process."""
    for pid in direct_children():
        if pid in live:
            continue
        try:
            done, _ = os.waitpid(pid, os.WNOHANG)
            if done:
                continue
            pgid = os.getpgid(pid)
            # Each worker owns a distinct session (start_new_session).
            # Do not signal a live worker's group or the supervisor group.
            if pgid in live or pgid == os.getpgrp():
                os.kill(pid, signal.SIGKILL)
            else:
                signal_group(pgid, signal.SIGKILL)
        except (ProcessLookupError, ChildProcessError):
            pass


class Worker:
    def __init__(self, name, argv):
        self.name, self.argv = name, argv
        self.proc, self.started, self.restart_at = None, 0.0, 0.0
        self.failures = 0

    def fail(self, now, code):
        self.failures += 1
        delay = min(RESTART_MAX, float(2 ** min(self.failures - 1, 5)))
        self.restart_at = now + delay
        emit(self.name, "exited", code=code, restart_seconds=delay)

    def poll(self, now, restarting):
        if self.proc is not None:
            code = self.proc.poll()
            if code is None:
                if now - self.started >= STABLE_AFTER:
                    self.failures = 0
                return
            # Its adopted descendants are handled by the subreaper; never
            # signal a reaped leader's potentially reusable PID/PGID.
            self.proc = None
            if restarting:
                self.fail(now, code)
            else:
                emit(self.name, "stopped", code=code)

    def start(self, now, cwd):
        if self.proc is not None or now < self.restart_at:
            return
        try:
            self.proc = subprocess.Popen(self.argv, cwd=cwd, stdin=subprocess.DEVNULL,
                                         start_new_session=True)
        except OSError as error:
            self.fail(now, error.errno)
            return
        self.started = now
        emit(self.name, "started", pid=self.proc.pid)


def run(repo, workers):
    stopping = False

    def request_stop(_sig, _frame):
        nonlocal stopping
        stopping = True

    signal.signal(signal.SIGTERM, request_stop)
    signal.signal(signal.SIGINT, request_stop)
    become_subreaper()
    # Verify procfs access before launching any subprocess.
    direct_children()
    try:
        while not stopping:
            now = time.monotonic()
            for worker in workers:
                worker.poll(now, True)
            live = {w.proc.pid for w in workers if w.proc is not None}
            reap_adopted(live)
            # Do not re-start either failed worker while stale adopted
            # descendants are still being cancelled/reaped.
            if not (set(direct_children()) - live):
                for worker in workers:
                    if not stopping:
                        worker.start(now, repo)
            time.sleep(POLL)
    finally:
        # Stop both children independently, then kill/reap adopted nested
        # Git/helper groups (remote push children use their own PGID).
        for worker in workers:
            if worker.proc is not None:
                signal_group(worker.proc.pid, signal.SIGTERM)
        deadline = time.monotonic() + STOP_GRACE
        hard_deadline = deadline + STOP_GRACE
        while True:
            now = time.monotonic()
            for worker in workers:
                worker.poll(now, False)
                if worker.proc is not None and now >= deadline:
                    signal_group(worker.proc.pid, signal.SIGKILL)
            live = {w.proc.pid for w in workers if w.proc is not None}
            reap_adopted(live)
            if not live and no_children():
                emit("supervisor", "stopped")
                break
            if now >= hard_deadline:
                raise RuntimeError("could not reap all mirror worker descendants")
            time.sleep(POLL)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--repo", type=Path, required=True, help="explicit native workspace root")
    p.add_argument("--binary", default="slicevcs", help="installed SliceVCS executable")
    p.add_argument("--interval-ms", type=int, default=1000)
    p.add_argument("--timeout-secs", type=int, default=60)
    p.add_argument("--max-stage-bytes", type=int, default=16 * 1024**3)
    a = p.parse_args()
    if sys.platform != "linux":
        p.error("Linux worker supervisor requires Linux")
    if not 100 <= a.interval_ms <= 60000 or not 1 <= a.timeout_secs <= 300:
        p.error("interval must be 100..60000ms and timeout 1..300s")
    if not 1 <= a.max_stage_bytes <= 4 * 1024**4:
        p.error("max-stage-bytes must be 1..4TiB")
    repo = a.repo.resolve(strict=True)
    if not (repo / ".jj").is_dir():
        p.error("explicit native workspace root must contain .jj")
    binary = shutil.which(a.binary)
    if binary is None:
        p.error("SliceVCS executable unavailable")
    binary = str(Path(binary).resolve(strict=True))
    common = ["--interval-ms", str(a.interval_ms)]
    workers = [
        Worker("local", [binary, "mirror", "worker", *common,
                         "--max-stage-bytes", str(a.max_stage_bytes)]),
        Worker("remote", [binary, "mirror", "remote", "worker", *common,
                          "--timeout-secs", str(a.timeout_secs)]),
    ]
    run(repo, workers)


if __name__ == "__main__":
    main()
