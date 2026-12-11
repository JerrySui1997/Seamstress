"""Read-only discovery of reusable assets from live pack manifests.

Uses only the standard library. No registry, cache, editor session, imports or
image processing: a newly added manifest is visible on the next invocation.
"""
import argparse
from collections import Counter
import json
from pathlib import Path, PurePosixPath
import re
import sys

REPO = Path(__file__).resolve().parents[1]
SCHEMAS = {"texture-workshop-asset-library", "texture-workshop-alpha-library"}


def required_text(value, field):
    if not isinstance(value, str) or not value.strip():
        raise ValueError(f"{field} must be a nonempty string")
    return value


def identifier(value, field):
    value = required_text(value, field)
    if not re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9_.-]*", value):
        raise ValueError(f"Invalid {field}: {value}")
    return value


def asset_path(base, value):
    value = required_text(value, "file path")
    rel = PurePosixPath(value)
    if rel.is_absolute() or ".." in rel.parts or "\\" in value or ":" in value:
        raise ValueError(f"Asset path must stay within its pack: {value}")
    path = (base / value).resolve()
    if not path.is_relative_to(base.resolve()) or not path.is_file():
        raise ValueError(f"Missing or outside-pack asset: {value}")
    return str(path)


def read_pack(path):
    if path.stat().st_size > 8 * 1024 * 1024:
        raise ValueError("Manifest exceeds 8 MiB")
    data = json.loads(path.read_text(encoding="utf-8-sig"))
    if not isinstance(data, dict):
        raise ValueError("Manifest must be an object")
    if data.get("schema") not in SCHEMAS:
        return None  # Project/export manifests are not asset libraries.
    if type(data.get("version")) is not int or data["version"] != 1:
        raise ValueError("Unsupported asset library version")
    pack_id = identifier(data.get("id"), "pack ID")
    name = required_text(data.get("name"), "pack name")
    legacy = data["schema"] == "texture-workshop-alpha-library"
    source = data.get("brushes" if legacy else "assets")
    if not isinstance(source, list):
        raise ValueError("Manifest must contain an asset list")
    assets, seen = [], set()
    for raw in source:
        if not isinstance(raw, dict):
            raise ValueError("Asset entry must be an object")
        local_id = identifier(raw.get("id"), "asset ID")
        if local_id in seen:
            raise ValueError(f"Duplicate asset ID: {local_id}")
        seen.add(local_id)
        tags = raw.get("tags", [])
        if not isinstance(tags, list) or not all(isinstance(t, str) for t in tags):
            raise ValueError(f"Invalid tags for {local_id}")
        # Adapt the existing alpha schema without rewriting packs or their hashes.
        tags = sorted(set(tags + [raw[k] for k in ("family", "collection") if isinstance(raw.get(k), str)]))
        entry = dict(id=f"{pack_id}/{local_id}", asset_id=local_id,
            name=required_text(raw.get("name"), "asset name"),
            kind="brush" if legacy else identifier(raw.get("kind"), "asset kind"),
            pack_id=pack_id, pack_name=name, manifest=str(path), tags=tags,
            file=asset_path(path.parent, raw.get("alpha" if legacy else "file")))
        for key in ("preview", "master"):
            if raw.get(key) is not None:
                entry[key] = asset_path(path.parent, raw[key])
        if legacy:
            entry["metadata"] = {k: raw[k] for k in (
                "family", "collection", "original_name", "source_size", "working_size",
                "suggested_brush", "circular_footprint_coverage_loss", "alpha_sha256") if k in raw}
        else:
            metadata = raw.get("metadata", {})
            if not isinstance(metadata, dict):
                raise ValueError(f"Invalid metadata for {local_id}")
            entry["metadata"] = metadata
        assets.append(entry)
    pack = dict(id=pack_id, name=name, manifest=str(path), asset_count=len(assets),
                kinds=dict(sorted(Counter(a["kind"] for a in assets).items())),
                tags=sorted({tag for a in assets for tag in a["tags"]}))
    for key, conventional in (("readme", "README.md"), ("catalog", "catalog.html")):
        value = data.get(key)
        if value is not None:
            pack[key] = asset_path(path.parent, value)
        elif (path.parent / conventional).is_file():
            pack[key] = asset_path(path.parent, conventional)
    pack["projects"] = [asset_path(path.parent, p.name) for p in sorted(path.parent.glob("*.twproj"))]
    return pack, assets


def discover(roots):
    packs, errors, visited = [], [], set()
    for root in roots:
        root = root.resolve()
        if not root.is_dir():
            errors.append(dict(path=str(root), error="Library root does not exist"))
            continue
        for candidate in sorted(root.rglob("manifest.json")):
            path = candidate.resolve()
            if path in visited:
                continue
            visited.add(path)
            try:
                if not path.is_relative_to(root):
                    raise ValueError("Manifest resolves outside library root")
                parsed = read_pack(path)
                if parsed is not None:
                    packs.append(parsed)
            except (OSError, UnicodeError, ValueError, RecursionError) as error:
                errors.append(dict(path=str(path), error=str(error)))
    counts = Counter(p[0]["id"] for p in packs)
    for pack_id, count in sorted(counts.items()):
        if count > 1:
            errors.append(dict(pack_id=pack_id, error="Duplicate pack ID; ambiguous packs excluded"))
    packs = sorted((p for p in packs if counts[p[0]["id"]] == 1), key=lambda p: p[0]["id"])
    return packs, errors


def words(value):
    return set(re.findall(r"\w+", value.casefold()))


def relevance(asset, terms):
    # Metadata relevance only. The author must inspect previews to judge quality.
    fields = [(words(asset["name"]), 5), (words(" ".join(asset["tags"])), 3),
              (words(asset["pack_name"]), 2),
              (words(asset["asset_id"] + " " + json.dumps(asset["metadata"], ensure_ascii=False)), 1)]
    return sum(max((weight for tokens, weight in fields if term in tokens), default=0) for term in terms)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=["list", "search"])
    parser.add_argument("query", nargs="*", help="Metadata search terms (any term, ranked)")
    parser.add_argument("--root", action="append", type=Path, help="Library root; repeat to scan several. Default: checkout assets/")
    parser.add_argument("--kind", help="Filter an asset kind, e.g. brush, texture, material, mesh")
    parser.add_argument("--pack", help="Filter a pack ID")
    parser.add_argument("--limit", type=int, default=20)
    parser.add_argument("--offset", type=int, default=0)
    args = parser.parse_args()
    if not 1 <= args.limit <= 1000 or args.offset < 0:
        parser.error("limit must be 1..1000; offset must be nonnegative")
    roots = args.root or [REPO / "assets"]
    found, errors = discover(roots)
    filtered = [(p, [a for a in assets if not args.kind or a["kind"] == args.kind])
                for p, assets in found if not args.pack or p["id"] == args.pack]
    assets = [a for _, items in filtered for a in items]
    result = dict(complete=not errors, roots=[str(p.resolve()) for p in roots],
                  asset_count=len(assets), errors=errors)
    if args.command == "list":
        result["packs"] = [dict(pack, matching_asset_count=len(items)) for pack, items in filtered if items or not args.kind]
    else:
        terms = words(" ".join(args.query))
        ranked = [(relevance(a, terms), a) for a in assets]
        ranked = [(score, asset) for score, asset in ranked if score or not terms]
        ranked.sort(key=lambda pair: (-pair[0], pair[1]["id"]))
        result.update(total=len(ranked), offset=args.offset, limit=args.limit,
            assets=[dict(asset, relevance=score) for score, asset in ranked[args.offset:args.offset+args.limit]])
    print(json.dumps(result, indent=2, ensure_ascii=True))
    return 0 if result["complete"] else 1


if __name__ == "__main__":
    sys.exit(main())
