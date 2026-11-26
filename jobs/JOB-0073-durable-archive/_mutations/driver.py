import hashlib, io, os, shutil, subprocess, sys

ROOT = r"D:\WorldCreation"
SESSION = os.path.join(ROOT, r"crates\world-sim\src\session.rs")
RETENTION = os.path.join(ROOT, r"crates\world-sim\src\retention.rs")
OUTDIR = os.path.join(ROOT, r".tmp\g2-mutations")
EVID = os.path.join(ROOT, r"jobs\JOB-0073-durable-archive\_mutations")

TARGET = os.environ.get("CARGO_TARGET_DIR", os.path.join(ROOT, r".tmp\target-main"))

MUTATIONS = [
    (
        "M1-verify-archive-is-skipped",
        SESSION,
        "        let digest = world.narrative.archive_digest;\n",
        "        if true {\n            return Ok(());\n        }\n        let digest = world.narrative.archive_digest;\n",
        "verify_archive returns Ok before reading the file, so a lost or tampered archive is accepted",
        [("cargo", ["test", "-p", "world-sim", "--test", "retention"])],
    ),
    (
        "M2-commit-before-the-write",
        SESSION,
        "        let records = plan.records();\n",
        "        crate::retention::commit_archive(&mut self.world, &plan);\n        let records = plan.records();\n",
        "the state is mutated before the file is written",
        [("cargo", ["test", "-p", "world-sim", "--test", "retention"])],
    ),
    (
        "M3-watermark-does-not-advance",
        RETENTION,
        "    state.narrative.archived_through = plan.through;\n",
        "    state.narrative.archived_through = EventSequence::FIRST;\n",
        "the commit leaves the watermark at zero while the digest moves on",
        [("cargo", ["test", "-p", "world-sim", "--test", "retention"])],
    ),
]


def sha(path):
    with open(path, "rb") as handle:
        return hashlib.sha256(handle.read()).hexdigest()


def run(cmd):
    env = dict(os.environ)
    env["CARGO_TARGET_DIR"] = TARGET
    out = subprocess.run(["cargo"] + cmd, cwd=ROOT, capture_output=True, text=True,
                         encoding="utf-8", errors="replace", env=env)
    return out.returncode, (out.stdout or "") + (out.stderr or "")


def outcome(code, text):
    if "error[E" in text or "could not compile" in text:
        return "BUILD-ERROR"
    return "KILLED" if code != 0 else "SURVIVED"


os.makedirs(OUTDIR, exist_ok=True)
os.makedirs(EVID, exist_ok=True)

pristine = {}
for path in {SESSION, RETENTION}:
    pristine[path] = io.open(path, encoding="utf-8").read()
    print("pristine %s %s" % (os.path.basename(path), sha(path)[:16]))

code, text = run(["test", "-p", "world-sim", "--test", "retention"])
io.open(os.path.join(OUTDIR, "baseline.txt"), "w", encoding="utf-8", newline="\n").write(text)
print("baseline exit=%d %s" % (code, "PASSED" if code == 0 else "FAILED"))
if code != 0:
    sys.exit("the pristine tree is not green; refusing to attribute anything")

summary = []
try:
    for name, path, needle, replacement, description, commands in MUTATIONS:
        source = pristine[path]
        count = source.count(needle)
        if count != 1:
            summary.append("%s: ANCHOR-ERROR (%d occurrences)" % (name, count))
            print(summary[-1])
            continue
        mutated = source.replace(needle, replacement)
        if name.startswith("M2"):
            later = "        crate::retention::commit_archive(&mut self.world, &plan);\n        // The removed prefix"
            if mutated.count(later) != 1:
                summary.append("%s: SECOND-ANCHOR-ERROR" % name)
                print(summary[-1])
                continue
            mutated = mutated.replace(later, "        // The removed prefix")
        io.open(path, "w", encoding="utf-8", newline="\n").write(mutated)
        try:
            verdict = None
            logs = []
            for tool, args in commands:
                code, text = run(args)
                logs.append(text)
                this = outcome(code, text)
                if this in ("KILLED", "BUILD-ERROR"):
                    verdict = this
                    break
            if verdict is None:
                verdict = "SURVIVED"
            body = "\n\n".join(logs)
            io.open(os.path.join(OUTDIR, name + ".txt"), "w", encoding="utf-8", newline="\n").write(
                "mutation: %s\nwhat it breaks: %s\nverdict: %s\n\n%s" % (name, description, verdict, body))
            killers = sorted({line.strip() for line in body.splitlines() if line.strip().startswith("---- ") and " stdout" in line})
            line = "%s: %s" % (name, verdict)
            if killers:
                line += " by " + ", ".join(killers[:3])
            summary.append(line)
            print(line)
        finally:
            io.open(path, "w", encoding="utf-8", newline="\n").write(pristine[path])
            same = io.open(path, encoding="utf-8").read() == pristine[path]
            print("  restore identical: %s" % same)
finally:
    for path, text in pristine.items():
        io.open(path, "w", encoding="utf-8", newline="\n").write(text)
    ok = all(io.open(path, encoding="utf-8").read() == text for path, text in pristine.items())
    print("final restore byte-identical: %s" % ok)
    code, text = run(["test", "-p", "world-sim", "--test", "retention"])
    print("post-restore exit=%d %s" % (code, "PASSED" if code == 0 else "FAILED"))
    io.open(os.path.join(OUTDIR, "post-restore.txt"), "w", encoding="utf-8", newline="\n").write(text)
    io.open(os.path.join(OUTDIR, "summary.txt"), "w", encoding="utf-8", newline="\n").write("\n".join(summary) + "\n")
