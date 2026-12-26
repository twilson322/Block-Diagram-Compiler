"""Turns the saved studies into the project page's data and README.md.

python3 tools/export_web_data.py <site page folder> <site projects.json>

Run the study and `cargo test --release > results/tests.txt` first. It stops if a result no longer
supports what the page says.
"""

import subprocess
import sys
import tempfile
from pathlib import Path
from types import SimpleNamespace

from page_export import require, study, write

SLUG = "block-diagram-compiler"
STUDIES = ("fuzz", "bugs", "mistakes", "speed", "plate")


def number(value):
    return f"{value:,}"


def table(columns, rows):
    return {"type": "table", "columns": columns, "rows": rows}


def diagrams_until_caught(bug):
    """How many random diagrams it takes on average until one shows the bug."""
    return bug["diagrams"] / bug["noticed"]


def check_claims(results):
    require(all(host["wrong"] == 0 for host in results.fuzz["hosts"]), "a host gave a wrong bit")
    waits = [diagrams_until_caught(bug) for bug in results.bugs["bugs"]]
    require(max(waits) * 20 < results.fuzz["diagrams"], "a bug could now stay hidden")
    rarest = results.bugs["bugs"][waits.index(max(waits))]
    require("x + 0" in rarest["name"], "another bug is now the best hidden one")
    for mistake in results.mistakes["mistakes"]:
        right = mistake["refused"] == mistake["right"] == results.mistakes["diagrams"]
        require(right, f"not every diagram was refused correctly: {mistake['name']}")
    examples = results.speed["examples"]
    require(all(e["optimized"]["bytes"] < 1000 for e in examples), "a controller is over 1 KB")
    removed = [e["plain"]["work"] - e["optimized"]["work"] for e in examples]
    require(max(removed) <= 2, "the optimizer now helps the examples, so say so")
    double, single = results.plate["precisions"]
    same = abs(double["millimeters"] - single["millimeters"]) < 0.05
    require(same and double["stayed"] == single["stayed"], "the two precisions differ now")


def charts(results):
    speed = results.speed
    return {
        "hosts": table(
            ["Compiled with", "Diagrams", "Wrong"],
            [
                [host["name"], number(host["diagrams"]), str(host["wrong"])]
                for host in results.fuzz["hosts"]
            ],
        ),
        "bugs": table(
            ["Added bug", "Found when present", "Diagrams until found"],
            [
                [
                    bug["name"],
                    f"{100 * bug['noticed'] / results.bugs['plants']:.0f}%",
                    f"{diagrams_until_caught(bug):.0f}",
                ]
                for bug in results.bugs["bugs"]
            ],
        ),
        "mistakes": table(
            ["Mistake", "Refused", "Correct reason given"],
            [
                [
                    kind["name"],
                    f"{number(kind['refused'])} of {number(results.mistakes['diagrams'])}",
                    number(kind["right"]),
                ]
                for kind in results.mistakes["mistakes"]
            ],
        ),
        "sizes": table(
            ["Controller", "Blocks", "Bytes", "Time per step"],
            [
                [
                    example["name"],
                    str(example["blocks"]),
                    str(example["optimized"]["bytes"]),
                    f"{example['optimized']['nanoseconds']:.1f} ns",
                ]
                for example in speed["examples"]
            ]
            + [
                [
                    "Marble, by hand",
                    "",
                    str(speed["byHand"]["bytes"]),
                    f"{speed['byHand']['nanoseconds']:.1f} ns",
                ]
            ],
        ),
        "compiler": table(
            ["Blocks", "Lines of C", "Time"],
            [
                [number(size["blocks"]), number(size["lines"]), f"{size['milliseconds']:.2g} ms"]
                for size in speed["compiler"]
            ],
        ),
        "savings": table(
            ["Diagram", "Steps before", "Steps after"],
            [
                [
                    example["name"],
                    str(example["plain"]["work"]),
                    str(example["optimized"]["work"]),
                ]
                for example in speed["examples"]
            ]
            + [
                [
                    "1,000 random diagrams",
                    number(speed["savings"]["before"]),
                    number(speed["savings"]["after"]),
                ]
            ],
        ),
        "plate": table(
            ["Precision", "Stayed on", "Average error"],
            [
                [
                    precision["name"],
                    f"{precision['stayed']} of {results.plate['runs']}",
                    f"{precision['millimeters']:.1f} mm",
                ]
                for precision in results.plate["precisions"]
            ],
        ),
    }


def small_example():
    """The text of the smallest diagram, and the step function that it becomes."""
    source = Path("diagrams/fan.diagram")
    with tempfile.TemporaryDirectory() as folder:
        command = ["target/release/blockc", str(source), "--out", folder]
        subprocess.run(command, check=True, capture_output=True)
        code = (Path(folder) / "fan.c").read_text()
    step = code[code.index("void fan_step") :].rstrip()
    one_limit = step.count("larger") == 1 and "larger(inputs->motor_heat" in step
    require(one_limit, "the example no longer shows a removed limit")
    return {"text": source.read_text().rstrip(), "code": step}


def numbers_for_text(results, small):
    speed = results.speed
    marble, hand, largest = (
        speed["examples"][0]["optimized"],
        speed["byHand"],
        speed["compiler"][-1],
    )
    waits = [diagrams_until_caught(bug) for bug in results.bugs["bugs"]]
    saved = 1 - speed["savings"]["after"] / speed["savings"]["before"]
    mistakes = results.mistakes
    return {
        "diagrams": number(results.fuzz["diagrams"]),
        "outputs": number(results.fuzz["outputs"]),
        "chipDiagrams": number(results.fuzz["hosts"][-1]["diagrams"]),
        "severalRates": number(results.fuzz["severalRates"]),
        "bugCount": str(len(results.bugs["bugs"])),
        "plants": number(results.bugs["plants"]),
        "rarest": f"{max(waits):.0f}",
        "wrongDiagrams": number(mistakes["diagrams"] * len(mistakes["mistakes"])),
        "marbleBytes": str(marble["bytes"]),
        "handBytes": str(hand["bytes"]),
        "extraBytes": f"{100 * (marble['bytes'] / hand['bytes'] - 1):.0f}%",
        "marbleTime": f"{marble['nanoseconds']:.1f}",
        "handTime": f"{hand['nanoseconds']:.1f}",
        "largeBlocks": number(largest["blocks"]),
        "largeTime": f"{largest['milliseconds']:.0f}",
        "saved": f"{100 * saved:.0f}%",
        "stayed": str(results.plate["precisions"][0]["stayed"]),
        "runs": str(results.plate["runs"]),
        "miss": f"{results.plate['precisions'][0]['millimeters']:.0f}",
        "smallCode": small["code"],
    }


def main(site_folder, registry_path):
    results = SimpleNamespace(**{name: study(name) for name in STUDIES})
    check_claims(results)
    small = small_example()
    extra = {"small": small, "bugs": [bug["name"] for bug in results.bugs["bugs"]]}
    write(
        SLUG, site_folder, registry_path, numbers_for_text(results, small), charts(results), extra
    )


if __name__ == "__main__":
    require(len(sys.argv) == 3, __doc__)
    main(*sys.argv[1:])
