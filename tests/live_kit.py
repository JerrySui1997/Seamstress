"""Compare real editor exports with selected native-engine kit experiments."""
from pathlib import Path
import argparse
import hashlib
import json
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT/'python'))
from texture_workshop import Client


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('executable')
    parser.add_argument('directory')
    parser.add_argument('--material')
    parser.add_argument('--output',default='live')
    args = parser.parse_args()
    executable = Path(args.executable).resolve()
    root = Path(args.directory).resolve()
    summary = json.loads((root/'summary.json').read_text())
    assert len(summary) == 11, 'Wait for the complete native benchmark'
    recommendations = json.loads((root/'recommendations.json').read_text()) if (root/'recommendations.json').exists() else {}
    out = root/args.output
    out.mkdir(exist_ok=False)
    session = out/'session.json'
    startup = subprocess.STARTUPINFO()
    startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
    startup.wShowWindow = 0
    records = []
    with (out/'native.log').open('w',encoding='utf8') as log:
        app = subprocess.Popen([str(executable),'--workspace',str(root),'--session',str(session)],
                               stdout=log,stderr=log,startupinfo=startup)
        try:
            deadline = time.monotonic()+20
            while not session.exists():
                if app.poll() is not None or time.monotonic()>deadline:
                    raise RuntimeError('Editor did not open its session')
                time.sleep(.05)
            c = Client(session)
            c.wait_for_render()
            gpu = c.view()
            assert gpu['gpu_available'] and not gpu['gpu_error'],gpu
            for asset in summary:
                name = asset['material']
                if args.material and name!=args.material:
                    continue
                ids = dict.fromkeys([asset['selected'][0], recommendations.get(name,{}).get('candidate',asset['selected'][0])])
                for id_ in ids:
                    c.open_project(root/name/(id_+'.project.json'))
                    state = c.wait_for_render()
                    target = out/(name+'-'+id_+'.png')
                    c.export(target)
                    expected = (root/name/(id_+'.png')).read_bytes()
                    assert target.read_bytes()==expected, name+' editor/engine export mismatch'
                    c.set_view(mode='texture',target='final',repeat=3,mip=0,grayscale=False)
                    capture = out/(name+'-'+id_+'-viewport.png')
                    c.capture(capture)
                    deadline = time.monotonic()+15
                    while not capture.exists():
                        if time.monotonic()>deadline:
                            raise TimeoutError(name+' capture')
                        time.sleep(.05)
                    records.append({'material':name,'candidate':id_,'size':state['size'],
                                    'editor_export_exact':True,'sha256':hashlib.sha256(expected).hexdigest(),
                                    'native_capture':capture.name})
                    print(name+'/'+id_+' native export and viewport passed',flush=True)
            # live_app.py separately verifies a clean exit after one-shot capture.
            (out/'verification.json').write_text(json.dumps({'gpu_device':gpu.get('gpu_device'),
                'assets':records,'all_editor_exports_exact':True,'artistic_acceptance':False},indent=2),encoding='utf8')
        finally:
            if app.poll() is None:
                app.terminate()
            app.wait(timeout=10)
            # This session belongs to the test process, which has now exited.
            session.unlink(missing_ok=True)


if __name__ == '__main__':
    main()
