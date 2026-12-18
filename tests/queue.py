"""Offline adapter contract. All calls use a fake in-memory queue."""
import contextlib
import io
import os
from pathlib import Path
import runpy
import tempfile
from unittest.mock import patch


def verify():
    with tempfile.TemporaryDirectory() as tmp, patch.dict(os.environ, {"HOME":tmp,"DEV_Q_SOCKET":"dev","DEV_Q_OWNER":"45:%1:123:0","Q_FROM":"studio/dev-1"}, clear=True):
        main = runpy.run_path("dev-q")["main"]
        records = {}
        def fixture(path, body=None, timeout=0):
            if path == "health":
                return {"ok":True}
            if path == "questions":
                assert body["from"] == "studio/dev-1"
                records["sample"] = dict(body,id="sample",status="open")
                return records["sample"]
            if path.endswith("/withdraw"):
                records["sample"]["status"]="withdrawn"
            if path.startswith("questions?"):
                return {"questions":list(records.values())}
            assert path.startswith("questions/sample")
            return records["sample"]
        api=main.__globals__
        api["request"]=fixture
        api["tm"]=lambda *args:"45:%1:123:0"
        with contextlib.redirect_stdout(io.StringIO()):
            assert main(["ask","--topic","theme","--option","Blue","Use blue?"])==0
            assert main(["wait","sample","0"])==2
            assert main(["list","--all","--json"])==0
            assert main(["--sweep","dev"])==0
            assert records["sample"]["status"]=="open"
            api["tm"]=lambda *args:"45:%1:456:0"
            assert main(["--sweep","dev"])==0
            assert main(["wait","sample","0"])==3
            assert not list(Path(tmp).rglob("sample.json"))
    print("Offline queue lifecycle and pane reuse OK")


if __name__=="__main__":
    verify()
