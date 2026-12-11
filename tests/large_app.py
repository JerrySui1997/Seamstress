"""Measure real native editor responsiveness on a 4K resampled kit fixture."""
from pathlib import Path
import json
import subprocess
import sys
import time
from PIL import Image

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "python"))
from texture_workshop import Client

def main():
    executable=Path(sys.argv[1]).resolve();output=Path(sys.argv[2]).resolve();output.mkdir(parents=True,exist_ok=False)
    original=ROOT/"assets/kit/Roof.png"
    with Image.open(original) as source:
        source.resize((4096,4096),Image.Resampling.BICUBIC).save(output/"source-4k.png")
    session=output/"session.json";startup=subprocess.STARTUPINFO();startup.dwFlags|=subprocess.STARTF_USESHOWWINDOW;startup.wShowWindow=0
    with (output/"native.log").open("w",encoding="utf8") as log:
        app=subprocess.Popen([str(executable),"--workspace",str(output),"--session",str(session),"--close-after-capture"],stdout=log,stderr=log,startupinfo=startup)
        try:
            deadline=time.monotonic()+15
            while not session.exists():
                if app.poll() is not None or time.monotonic()>deadline:raise RuntimeError("Native editor did not open")
                time.sleep(0.05)
            client=Client(session);client.wait_for_render();start=time.perf_counter();client.import_source("source-4k.png");client.wait_for_render();import_seconds=time.perf_counter()-start
            client.apply_preset("painted");latencies=[];start=time.perf_counter()
            while True:
                tick=time.perf_counter();state=client.call("render.status");latencies.append(time.perf_counter()-tick)
                if state.get("error"):raise RuntimeError(state["error"])
                if state["ready"]:break
                if time.perf_counter()-start>60:raise TimeoutError("4K stack did not complete")
                time.sleep(0.05)
            stack_seconds=time.perf_counter()-start
            client.set_view(mip=2);tick=time.perf_counter();client.call("render.status");mip_followup=time.perf_counter()-tick
            client.capture(output/"native-4k-review.png");app.wait(timeout=30)
            result={"fixture":"Actual roof crop resampled to 4096; no added source detail","import_and_initial_render_seconds":import_seconds,"painted_stack_seconds":stack_seconds,"maximum_api_roundtrip_ms":max(latencies)*1000,"mip_followup_roundtrip_ms":mip_followup*1000,"output_size":state["size"],"native_exit_code":app.returncode}
            (output/"performance.json").write_text(json.dumps(result,indent=2),encoding="utf8");print(json.dumps(result,indent=2))
        finally:
            if app.poll() is None:app.terminate();app.wait(timeout=10)

if __name__=="__main__":main()
