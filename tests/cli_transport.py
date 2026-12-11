"""Process helpers for native and unattended CLI acceptance cases."""
import json
import os
from pathlib import Path
import subprocess
from tempfile import NamedTemporaryFile


def request(executable, session, method, params, *, env=None, style="call", timeout=120):
    command = [str(executable), "agent", "--session", str(session)]
    options = dict(text=True, encoding="utf-8", capture_output=True, env=env,
                   timeout=timeout, creationflags=subprocess.CREATE_NO_WINDOW)
    if style == "cli":
        payload = json.dumps(dict(id=1, method=method, params=params)) + "\n"
        result = subprocess.run([*command, "stream"], input=payload, **options)
        response = json.loads(result.stdout)
        assert result.returncode == 0 and response["id"] == 1, result.stderr
        return response
    assert style == "call"
    with NamedTemporaryFile(mode="w", encoding="utf-8", suffix=".json",
                            dir=Path(session).parent, delete=False) as file:
        params_path = Path(file.name)
        try:
            json.dump(params, file)
            file.close()
            result = subprocess.run([*command, "call", method, "--params-file",
                                     str(params_path)], **options)
            response = json.loads(result.stdout)
            assert (result.returncode == 0) == response["ok"], result.stderr
            return response
        finally:
            os.unlink(params_path)


def discover(executable, session, *args):
    result = subprocess.run([str(executable), "agent", "--session", str(session), *args],
                            capture_output=True, timeout=30,
                            creationflags=subprocess.CREATE_NO_WINDOW)
    response = json.loads(result.stdout)
    assert result.returncode == 0 and response["source"] == "live_session", response
    return response["result"]


def call(executable, session, method, **params):
    from texture_workshop import WorkshopError

    response = request(executable, session, method, params)
    if not response["ok"]:
        raise WorkshopError(response["error"], response["error_code"])
    return response["result"]
