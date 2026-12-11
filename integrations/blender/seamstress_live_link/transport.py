"""Local authenticated RPC with nonblocking reads for Blender's main-loop timer."""
import ctypes
from ctypes import wintypes
import errno
import ipaddress
import json
from pathlib import Path
import socket
import time


class Request:
    def __init__(self, session_file, method, params, timeout=12):
        info = json.loads(Path(session_file).read_text(encoding="utf-8"))
        host, port = info["address"].rsplit(":", 1)
        if info["api_version"] != 1 or not ipaddress.IPv4Address(host).is_loopback:
            raise ValueError("Choose a local Seamstress session")
        self.workspace = Path(info["workspace"]).resolve()
        self.request = json.dumps(dict(token=info["token"], method=method, params=params)).encode() + b"\n"
        self.received = bytearray()
        self.deadline = time.monotonic() + timeout
        self.sock = socket.socket()
        try:
            self.sock.setblocking(False)
            err = self.sock.connect_ex((host, int(port)))
            if err not in (0, errno.EINPROGRESS, errno.EWOULDBLOCK, 10035):
                raise ConnectionError("Seamstress is unavailable")
        except Exception:
            self.close()
            raise

    def close(self):
        self.sock.close()

    def step(self):
        """Return (complete, result). Each call does bounded work."""
        if time.monotonic() > self.deadline:
            raise TimeoutError("Seamstress did not reply in time")
        try:
            if self.request:
                self.request = self.request[self.sock.send(self.request):]
                if self.request:
                    return False, None
            part = self.sock.recv(65536)
        except BlockingIOError:
            return False, None
        except OSError as exc:
            if exc.errno in (errno.ENOTCONN, 10057):
                return False, None
            raise
        if not part:
            raise ConnectionError("Seamstress disconnected")
        self.received.extend(part)
        if len(self.received) > 4_000_000:
            raise ValueError("Seamstress reply exceeds the size limit")
        if b"\n" not in part:
            return False, None
        reply = json.loads(self.received)
        if not reply.get("ok"):
            raise RuntimeError(str(reply.get("error", "Seamstress rejected the request")))
        return True, reply["result"]


class Mapping:
    """Open an existing Windows pagefile mapping. Never create a missing mapping."""
    def __init__(self, name, size):
        if not isinstance(size, int) or not 0 < size <= 768 * 1024 ** 2:
            raise ValueError("Invalid shared image buffer size")
        kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        kernel.OpenFileMappingW.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.LPCWSTR]
        kernel.OpenFileMappingW.restype = wintypes.HANDLE
        kernel.MapViewOfFile.argtypes = [wintypes.HANDLE, wintypes.DWORD, wintypes.DWORD,
                                         wintypes.DWORD, ctypes.c_size_t]
        kernel.MapViewOfFile.restype = ctypes.c_void_p
        kernel.CloseHandle.argtypes = [wintypes.HANDLE]
        kernel.UnmapViewOfFile.argtypes = [ctypes.c_void_p]
        self.kernel = kernel
        handle = kernel.OpenFileMappingW(4, False, name)  # FILE_MAP_READ
        if not handle:
            raise FileNotFoundError("Texture frame expired")
        try:
            self.address = kernel.MapViewOfFile(handle, 4, 0, 0, size)
            if not self.address:
                raise OSError("Could not map Seamstress pixels")
        finally:
            kernel.CloseHandle(handle)
        self.buffer = (ctypes.c_ubyte * size).from_address(self.address)

    def close(self):
        if self.address:
            self.buffer = None
            self.kernel.UnmapViewOfFile(self.address)
            self.address = None
