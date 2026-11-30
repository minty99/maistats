"""Collect maimai DX chart statistics from the maishift API.

For each supported displayed level and rating band, ``GET /api/v1/stats/level-charts``
returns the achievement distribution of every chart at that level.  The result is
written as one JSON file that CI uploads to R2, so the Discord bot never calls
maishift directly.

Requires ``MAISHIFT_API_KEY`` (an app key from maishift Settings > Developer).
Uses only the Python standard library.
"""

from __future__ import annotations

import argparse
import json
import os
import sys
import time
from datetime import datetime, timezone
from pathlib import Path
from typing import Any
from urllib.error import HTTPError, URLError
from urllib.parse import urlencode
from urllib.request import Request, urlopen


API_BASE_URL = "https://maimai.shiftpsh.com/api/v1"
REGION = "intl"
# Displayed levels as stored in the output file, mapped to the API `level` value.
LEVELS = {
    "LEVEL_13": "13",
    "LEVEL_13_PLUS": "13+",
    "LEVEL_14": "14",
    "LEVEL_14_PLUS": "14+",
}
RATING_RANGES = (
    (13000, 13500),
    (13500, 14000),
    (14000, 14250),
    (14250, 14500),
    (14500, 14750),
    (14750, 15000),
    (15000, 15250),
    (15250, 15500),
    (15500, 15750),
    (15750, 16000),
    (16000, 16250),
    (16250, 16500),
    (16500, 16750),
    (16750, 17000),
)
# Score bands from the API, lowest first. FULL_COMBO / FULL_COMBO_PLUS /
# ALL_PERFECT count combos alongside the bands and are not part of them.
SCORE_BANDS = (
    "LT_94",
    "AAA",
    "S",
    "S_PLUS",
    "SS",
    "SS_PLUS",
    "SSS",
    "SSS_PLUS_WITHOUT_AP",
    "ALL_PERFECT_PLUS",
)
# Each rank counts its own band and every band above it.
RANK_FIRST_BAND = {
    "AAA": "AAA",
    "S": "S",
    "S+": "S_PLUS",
    "SS": "SS",
    "SS+": "SS_PLUS",
    "SSS": "SSS",
    "SSS+": "SSS_PLUS_WITHOUT_AP",
}
LEVEL_CHARTS_COST = 15
DEFAULT_OUTPUT = Path(__file__).resolve().parent.parent / "data" / "maishift_stats.json"


class CollectionError(RuntimeError):
    """Raised when the API response is incompatible with the collector."""


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description=(
            "Collect maishift achievement statistics for charts displayed at "
            "levels 13 through 14+."
        )
    )
    parser.add_argument(
        "-o",
        "--output",
        type=Path,
        default=DEFAULT_OUTPUT,
        help=f"JSON output path (default: {DEFAULT_OUTPUT}).",
    )
    parser.add_argument(
        "--timeout",
        type=float,
        default=30.0,
        help="HTTP request timeout in seconds (default: 30).",
    )
    parser.add_argument(
        "--user-agent",
        default="maistats-stats-collector/2.0",
        help="User-Agent header used for requests.",
    )
    return parser.parse_args()


class MaishiftClient:
    """Small maishift API client that stays inside the app's rate budget."""

    def __init__(self, api_key: str, timeout: float, user_agent: str) -> None:
        self.api_key = api_key
        self.timeout = timeout
        self.user_agent = user_agent
        self.remaining: int | None = None

    def get(self, path: str, params: dict[str, str], cost: int) -> Any:
        # The budget refills at 2 units/s. Waiting before a request that would
        # overdraw it avoids 429s instead of reacting to them.
        if self.remaining is not None and self.remaining < cost:
            time.sleep((cost - self.remaining) / 2 + 0.5)

        url = f"{API_BASE_URL}{path}?{urlencode(params)}"
        request = Request(
            url,
            headers={
                "Accept": "application/json",
                "User-Agent": self.user_agent,
                "X-API-Key": self.api_key,
            },
        )
        for attempt in range(5):
            try:
                with urlopen(request, timeout=self.timeout) as response:
                    self._record_remaining(response.headers.get("X-RateLimit-Remaining"))
                    return json.load(response)
            except HTTPError as exc:
                self._record_remaining(exc.headers.get("X-RateLimit-Remaining"))
                if exc.code == 429 and attempt < 4:
                    retry_after = int(exc.headers.get("Retry-After") or "5")
                    time.sleep(max(retry_after, 1))
                    continue
                raise CollectionError(
                    f"GET {path} failed: HTTP {exc.code} {error_code(exc)}"
                ) from exc
            except (URLError, TimeoutError) as exc:
                if attempt < 4:
                    time.sleep(2 ** attempt)
                    continue
                raise CollectionError(f"GET {path} failed: {exc}") from exc
        raise CollectionError(f"GET {path} kept hitting the rate limit")

    def _record_remaining(self, value: str | None) -> None:
        if value is not None and value.isdigit():
            self.remaining = int(value)


def error_code(exc: HTTPError) -> str:
    try:
        body = json.loads(exc.read().decode("utf-8"))
        return str(body.get("error", {}).get("code", ""))
    except (ValueError, AttributeError):
        return ""


def achieved_by_rank(players: int, counts: dict[str, int]) -> dict[str, int]:
    # An AP (not AP+) from 100.5% up is in no score band, so whatever the bands
    # leave out of `players` belongs above SSS+.
    banded = sum(counts[band] for band in SCORE_BANDS)
    unbanded_ap = max(players - banded, 0)
    achieved = {}
    for rank, first_band in RANK_FIRST_BAND.items():
        start = SCORE_BANDS.index(first_band)
        achieved[rank] = sum(counts[band] for band in SCORE_BANDS[start:]) + unbanded_ap
    return achieved


def chart_catalog(songs_response: dict[str, Any]) -> dict[int, dict[str, Any]]:
    catalog = {}
    for song in songs_response["songs"]:
        for chart in song["charts"]:
            catalog[chart["id"]] = {
                "track_id": chart["id"],
                "song_title": song["title"],
                "artist": song["artist"] or "",
                "genre": song["genre"],
                "chart_type": song["type"],
                "difficulty": chart["difficulty"],
                "internal_level": chart["internalLevel"] / 10,
            }
    return catalog


def collect(client: MaishiftClient) -> dict[str, Any]:
    print("Fetching maishift song catalog ...", file=sys.stderr)
    catalog = chart_catalog(client.get("/songs", {"region": REGION}, cost=10))

    charts: dict[int, dict[str, Any]] = {}
    for display_level, api_level in LEVELS.items():
        print(f"Fetching distributions for {display_level} ...", file=sys.stderr)
        for rating_index, (minimum, maximum) in enumerate(RATING_RANGES):
            response = client.get(
                "/stats/level-charts",
                {"region": REGION, "level": api_level, "rating": f"{minimum}-{maximum}"},
                cost=LEVEL_CHARTS_COST,
            )
            band = response.get("band") or {}
            if band.get("from") != minimum or band.get("to") != maximum:
                raise CollectionError(
                    f"level-charts returned band {band} for {minimum}-{maximum}"
                )
            for row in response["charts"]:
                meta = catalog.get(row["chartId"])
                if meta is None:
                    continue
                chart = charts.setdefault(
                    row["chartId"],
                    {**meta, "display_level": display_level, "stats": {}},
                )
                # Suppressed groups (fewer than 5 players) carry no figures.
                if row["suppressed"] or row["counts"] is None:
                    continue
                chart["stats"][str(rating_index)] = {
                    "total": row["players"],
                    "achieved": achieved_by_rank(row["players"], row["counts"]),
                }

    return {
        "schema_version": 1,
        "source": f"{API_BASE_URL}/stats/level-charts",
        "region": REGION,
        "levels": list(LEVELS),
        "rating_ranges": [
            {"index": index, "min": minimum, "max_exclusive": maximum}
            for index, (minimum, maximum) in enumerate(RATING_RANGES)
        ],
        "ranks": list(RANK_FIRST_BAND),
        "fetched_at": datetime.now(timezone.utc).isoformat(),
        "count": len(charts),
        "charts": sorted(charts.values(), key=lambda chart: chart["track_id"]),
    }


def main() -> int:
    args = parse_args()
    api_key = os.environ.get("MAISHIFT_API_KEY", "").strip()
    if not api_key:
        print("error: MAISHIFT_API_KEY is required", file=sys.stderr)
        return 1

    try:
        data = collect(MaishiftClient(api_key, args.timeout, args.user_agent))
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_text(
            json.dumps(data, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
        )
    except (CollectionError, OSError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1

    print(f"Wrote {data['count']} charts to {args.output}", file=sys.stderr)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
