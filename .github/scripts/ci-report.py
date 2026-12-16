#!/usr/bin/env python3
"""CI başarısız olduğunda log özetini GitHub annotation + check-run output'a yazar.

Sandbox'tan Actions logları indirilemediği için hata detayları bu yolla
API üzerinden okunur (api.github.com erişilebilir).

İyileştirme: log önce taranıp hata blokları (error/panicked/FAILED) ayrı bir
"ÖZET" bölümüne çıkarılır — böylece annotation'ların ilk parçası her zaman
asıl hatayı içerir.
"""
import json
import os
import re
import sys
import urllib.request

MAX_CHARS = 58000
MAX_ANNOTATIONS = 8
CHUNK_CHARS = 3500
ERR_SUMMARY_MAX = 20000

ERROR_RE = re.compile(
    r"(error\[E\d+\]|error: could not|error: aborting|panicked at|"
    r"^test .* \.\.\. FAILED|^failures:$|^assertion.*failed)",
    re.M,
)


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
    return "\n".join(parts)


def extract_error_blocks(text, ctx_before=4, ctx_after=24, max_blocks=12):
    """Hata satırlarının çevresini çıkar — annotation ilk parçasında dursun."""
    lines = text.splitlines()
    blocks = []
    last_hit = -99
    for i, ln in enumerate(lines):
        if ERROR_RE.search(ln):
            if i - last_hit < 12:
                continue
            last_hit = i
            a = max(0, i - ctx_before)
            b = min(len(lines), i + ctx_after)
            blocks.append("\n".join(lines[a:b]))
            if len(blocks) >= max_blocks:
                break
    out = "\n\n~~~~\n\n".join(blocks)
    if len(out) > ERR_SUMMARY_MAX:
        out = out[:ERR_SUMMARY_MAX] + "\n...[özet kırpıldı]..."
    return out


def truncate_center(text):
    if len(text) <= MAX_CHARS:
        return text
    half = (MAX_CHARS - 60) // 2
    return text[:half] + "\n...[kirpildi]...\n" + text[-half:]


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
            {"output": {"title": "CI hata logu", "summary": text[:65000]}}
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
    full = read_logs(sys.argv[1:])
    errs = extract_error_blocks(full)
    body = truncate_center(full)
    if errs:
        text = f"===== HATA ÖZETİ =====\n{errs}\n\n{body}"
        text = text[: MAX_CHARS + ERR_SUMMARY_MAX]
    else:
        text = body
    emit_annotations(text)
    patch_check_runs(text)


if __name__ == "__main__":
    main()
