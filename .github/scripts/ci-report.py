#!/usr/bin/env python3
"""CI başarısız olduğunda log özetini GitHub annotation + check-run output'a yazar.

Sandbox'tan Actions logları indirilemediği için hata detayları bu yolla
API üzerinden okunur (api.github.com erişilebilir).
"""
import json
import os
import sys
import urllib.request

MAX_CHARS = 58000
MAX_ANNOTATIONS = 8
CHUNK_CHARS = 3500


def read_logs(paths):
    parts = []
    for p in paths:
        try:
            with open(p, encoding="utf-8", errors="replace") as f:
                content = f.read()
            if content.strip():
                parts.append(f"===== {p} =====\n{content}")
        except OSError:
            pass
    if not parts:
        return "Log dosyasi bulunamadi."
    text = "\n".join(parts)
    if len(text) > MAX_CHARS:
        half = MAX_CHARS // 2
        text = text[:half] + "\n...[kirpildi]...\n" + text[-half:]
    return text


def escape(s):
    return s.replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A")


def emit_annotations(text):
    lines = text.splitlines()
    chunks, cur = [], []
    for ln in lines:
        cur.append(ln)
        if len("\n".join(cur)) >= CHUNK_CHARS:
            chunks.append("\n".join(cur))
            cur = []
    if cur:
        chunks.append("\n".join(cur))
    for c in chunks[:MAX_ANNOTATIONS]:
        print(f"::error title=craftya CI::{escape(c)}")


def patch_check_runs(text):
    repo = os.environ.get("GITHUB_REPOSITORY")
    sha = os.environ.get("GITHUB_SHA")
    token = os.environ.get("GITHUB_TOKEN")
    if not (repo and sha and token):
        print("check-run atlaniyor: env eksik", file=sys.stderr)
        return
    headers = {
        "Authorization": f"Bearer {token}",
        "Accept": "application/vnd.github+json",
        "User-Agent": "craftya-ci",
    }
    try:
        url = f"https://api.github.com/repos/{repo}/commits/{sha}/check-runs"
        req = urllib.request.Request(url, headers=headers)
        with urllib.request.urlopen(req, timeout=30) as r:
            runs = json.load(r).get("check_runs", [])
        body = json.dumps(
            {"output": {"title": "CI hata logu", "summary": text}}
        ).encode()
        for run in runs:
            rid = run["id"]
            req2 = urllib.request.Request(
                f"https://api.github.com/repos/{repo}/check-runs/{rid}",
                data=body,
                method="PATCH",
                headers={**headers, "Content-Type": "application/json"},
            )
            try:
                urllib.request.urlopen(req2, timeout=30)
                print(f"check-run {rid} guncellendi")
            except Exception as e:
                print(f"check-run {rid} guncellenemedi: {e}", file=sys.stderr)
    except Exception as e:
        print(f"check-run listelenemedi: {e}", file=sys.stderr)


def main():
    text = read_logs(sys.argv[1:])
    emit_annotations(text)
    patch_check_runs(text)


if __name__ == "__main__":
    main()
