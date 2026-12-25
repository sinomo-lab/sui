import os

import pytest

import sinomo_ui as sui


def pytest_collection_modifyitems(config, items):
    if os.environ.get("SUI_DESKTOP_TESTS") == "1":
        return
    skip = pytest.mark.skip(reason="opens desktop windows; set SUI_DESKTOP_TESTS=1")
    for item in items:
        if "desktop" in item.keywords:
            item.add_marker(skip)


@pytest.fixture
def exceptions():
    """Collect callback exceptions instead of printing them."""
    seen: list[BaseException] = []
    previous = sui.set_exception_handler(seen.append)
    try:
        yield seen
    finally:
        sui.set_exception_handler(previous)
        # A captured traceback can keep the test frame and its RunningApp
        # alive until a later worker triggers cyclic GC. Release it here,
        # on the UI thread, after the test has inspected the exception.
        for error in seen:
            error.__traceback__ = None
        seen.clear()
