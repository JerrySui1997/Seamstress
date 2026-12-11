# Reusable authoring assets

Use the [live asset discovery and selection workflow](../docs/AssetLibrary.md)
before choosing inputs for a texturing task:

```powershell
python tools/asset_library.py list
python tools/asset_library.py search <mark-or-material> --kind brush
```

The inventory scans pack manifests under this directory on every query. A new
pack becomes discoverable when its folder and supported manifest are added;
there is no maintained pack list and no per-pack skill update. Asset metadata
guides a shortlist; inspect previews and judge the fit to the intended result.

Loose source assets such as `kit/` remain preserved inputs; without a supported
library manifest they are not part of the searchable inventory. The discovery
guide defines the generic manifest and compatibility with existing alpha packs.
