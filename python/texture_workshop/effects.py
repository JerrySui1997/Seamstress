"""Out-of-process custom effect contract; Pillow helpers are optional."""
from dataclasses import dataclass
from pathlib import Path
import json
import sys

@dataclass(frozen=True)
class EffectContext:
    input_path: Path
    output_path: Path
    parameters: dict

    def image(self):
        from PIL import Image
        with Image.open(self.input_path) as image:
            return image.copy()

    def save_image(self, image):
        image.save(self.output_path, format="PNG")

def run_effect(function):
    if len(sys.argv) != 2:
        raise RuntimeError("Run this effect through Seamstress")
    request = json.loads(Path(sys.argv[1]).read_text(encoding="utf8"))
    if request.get("api_version") != 1:
        raise RuntimeError("Unsupported Seamstress effect API version")
    function(EffectContext(Path(request["input_path"]), Path(request["output_path"]), request.get("parameters", {})))
