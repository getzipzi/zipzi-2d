"""Recovery-aware transfers shared by animation and installed recipes."""

from collections.abc import Callable, Generator, Mapping
from functools import partial
import json
import struct
from typing import Any
from ._kernel import Blob, _run_steps, _BLOB_CHUNK_BYTES as CHUNK


def read_all(blob: Blob) -> bytes:
    """Read owned bulk data without exceeding the per-call transfer bound."""
    if blob.length == 0:
        return b""

    def steps() -> Generator[Callable[[], Any], Any, bytes]:
        payload = bytearray()
        while len(payload) < blob.length:
            offset = len(payload)
            chunk: bytes = yield partial(
                blob.read, offset, min(CHUNK, blob.length - offset)
            )
            if not chunk:
                raise ValueError("Unexpected end of Blob")
            payload.extend(chunk)
        return bytes(payload)

    return _run_steps(steps())


def observation_packets(payload: bytes) -> tuple[tuple[Mapping[str, Any], bytes], ...]:
    """Decode observation headers and PNGs; reject incomplete or trailing packets."""
    packets: list[tuple[Mapping[str, Any], bytes]] = []
    offset = 0
    while offset < len(payload):
        if len(payload) - offset < 4:
            raise ValueError("Incomplete observation header length")
        (header_length,) = struct.unpack_from(">I", payload, offset)
        offset += 4
        end = offset + header_length
        if end > len(payload):
            raise ValueError("Incomplete observation header")
        header = json.loads(payload[offset:end])
        size = header["png_bytes"]
        if type(size) is not int or size < 0 or end + size > len(payload):
            raise ValueError("Invalid observation PNG length")
        packets.append((header, payload[end : end + size]))
        offset = end + size
    return tuple(packets)
