import re
from pathlib import Path

import polars as pl

RUNS = Path("math_runs")
NUMBER = re.compile(r"-?\d[\d,]*(?:\.\d+)?(?:/\d+)?")


def to_number(token):
    token = token.replace(",", "")
    if "/" in token:
        a, b = token.split("/")
        return float(a) / float(b) if float(b) else None
    return float(token)


def grade(output: str, target: str) -> bool:
    gold = to_number(target)
    values = [to_number(t) for t in NUMBER.findall(output)]
    values = [v for v in values if v is not None]
    return bool(values) and abs(values[-1] - gold) < 1e-6


def score_file(path: Path) -> pl.DataFrame:
    df = pl.read_ndjson(path)
    ok = [grade(o, t) for o, t in zip(df["output"], df["target"])]
    return df.select("problem_id", "level").with_columns(
        pl.Series("correct", ok), pl.lit(path.stem).alias("model")
    )


def main():
    frames = [score_file(p) for p in sorted(RUNS.glob("*.jsonl"))]
    scores = pl.concat(frames)
    overall = (
        scores.group_by("model")
        .agg(pl.col("correct").mean().round(4).alias("accuracy"), pl.len().alias("n"))
        .sort("accuracy", descending=True)
    )
    per_level = (
        scores.group_by("model", "level")
        .agg(pl.col("correct").mean().round(3))
        .sort("model", "level")
        .pivot(on="level", index="model", values="correct")
    )
    print(overall)
    print(per_level)
    scores.write_csv(RUNS / "graded.csv")


if __name__ == "__main__":
    main()
