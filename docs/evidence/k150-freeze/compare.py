"""Compare a serial EX280 test log with the published observation set.

Run from the evidence checkout. The log may come from another machine.
Only the caller supplies the firmware. The comparison never runs a guest.
"""
import argparse
import csv
import hashlib
from collections import Counter
from pathlib import Path

HERE = Path(__file__).resolve().parent
COLUMNS = ("case mode window_tick elapsed pcnt callbacks gaps fifo_bytes busy dma dfs "
           "commit last_busy overlap writes at80 at160 frames fills dma_wait wall_us active").split()


def require(ok, message):
    if not ok:
        raise ValueError(message)


def inputs(root):
    changed = []
    for line in (HERE.parent / "k150-challenge/firmware.sha256").read_text().splitlines():
        digest, name = line.split(maxsplit=1)
        path = root / name
        require(path.is_file(), f"Supply the isolated EX279 input {name}")
        if hashlib.sha256(path.read_bytes()).hexdigest() != digest:
            changed.append(name)
    return changed


def observations(log):
    lines = log.splitlines()
    # Require completion of the entire challenge binary, even if a selected
    # subset produced all the printed records before a different test failed.
    require(any(line.startswith("test result: ok. 21 passed; 0 failed; 0 ignored;")
                and "0 filtered out" in line for line in lines)
            and "test result: FAILED" not in log,
            "Run all 21 challenge tests serially with --include-ignored --nocapture")
    rows = []
    for line in lines:
        if line.startswith("EX280,"):
            row = line.split(",")[1:]
            require(len(row) == len(COLUMNS), "Use the EX280 observation format")
            case, mode = row[:2]
            require(case.replace("-", "").isalnum() and mode.replace("(", "").replace(")", "").isalnum(),
                    "Check the case and mode labels")
            gaps = row[6]
            require(all(v.isdecimal() for i,v in enumerate(row) if i not in (0,1,6))
                    and (not gaps or all(len(pair.split("-")) == 2 and all(n.isdecimal() for n in pair.split("-"))
                                        for pair in gaps.split("|"))), "Check the numeric observation fields")
            rows.append(row)
    return rows


def compare(rows, reference):
    # Cases can repeat, notably the fine run at 240468. Preserve multiplicity.
    idx = [i for i, field in enumerate(COLUMNS) if field != "wall_us"]
    def counts(data):
        return Counter(tuple(row[i] for i in idx) for row in data)
    a, b = counts(rows), counts(reference)
    delta = sorted({row[:2] for row in (a-b)+(b-a)})
    require(not delta, f"Check input identities, toolchain and changed observations for {delta}")


def verify(root, log):
    changed = inputs(root)
    rows = observations(log.read_text(errors="replace"))
    with (HERE / "mixed.csv").open(newline="") as data:
        reader = csv.reader(data)
        require(next(reader) == COLUMNS, "Use the EX280 receipt from the same revision")
        reference = list(reader)
    if changed:
        print("New input set. Changed files:", ", ".join(changed))
    compare(rows, reference)
    print(f"{len(rows)} mixed observations match excluding host time.")
    require(not changed, "Use the recorded binaries for exact replay, or document this as a new build.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("inputs", type=Path, help="isolated input root, including the S3 ROM")
    parser.add_argument("log", type=Path, help="serial challenge stdout")
    args = parser.parse_args()
    try:
        verify(args.inputs, args.log)
    except (OSError, ValueError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
