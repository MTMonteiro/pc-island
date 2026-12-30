#!/usr/bin/env python3
"""Monta o pacote para a Chrome Web Store: a extensão, com ícones e sem o campo "key", que é só para a versão instalada à mão."""
import json, pathlib, zipfile
VERSAO = "1.5.1"

aqui = pathlib.Path(__file__).parent
ext = aqui.parent / "app" / "extensao"
m = json.loads((ext / "manifest.json").read_text(encoding="utf-8"))
m.pop("key")
# A loja pede um número maior a cada pacote, mesmo quando só o nome ou as imagens mudam.
m["version"] = VERSAO
m["icons"] = {n: f"icones/{n}.png" for n in ("16", "32", "48", "128")}
saida = aqui / f"pc-island-extensao-{m['version']}.zip"
with zipfile.ZipFile(saida, "w", zipfile.ZIP_DEFLATED) as z:
    z.writestr("manifest.json", json.dumps(m, ensure_ascii=False, indent=2))
    for f in ("fundo.js", "pagina.js"): z.write(ext / f, f)
    for f in m["icons"].values(): z.write(aqui / f, f)
print(saida)
