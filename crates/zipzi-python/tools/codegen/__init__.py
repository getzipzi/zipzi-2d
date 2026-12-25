"""Naming shared by generated authoring values and their documentation."""

import re


def enum_member(rust_name: str) -> str:
    return re.sub(r"(?<!^)(?=[A-Z])", "_", rust_name).upper()
