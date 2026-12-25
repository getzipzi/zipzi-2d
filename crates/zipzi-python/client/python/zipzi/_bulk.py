"""Recovery-aware transfers shared by animation and installed recipes."""

from collections.abc import Mapping
import json
import struct
from typing import Any
from ._kernel import Blob


def read_all(blob: Blob) -> bytes:
    """Read owned bulk data without exceeding the per-call transfer bound."""
    return blob.read()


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
