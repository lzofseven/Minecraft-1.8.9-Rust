#!/usr/bin/env python3
"""Gera o ícone do APK (mc-android/res) a partir da logo do projeto (docs/logo.png, arte original).

Ícone adaptativo (Android 8+, o mínimo do APK): fundo liso na cor da borda da logo e, na frente, a logo a 68% da camada
de 108 dp. A caixa (75% da logo) fica com ~55 dp, inteira até na máscara redonda de 72 dp; o que sobra da janela
visível é o próprio escuro da logo ou o fundo da mesma cor. Também gera o PNG comum (logo inteira) por densidade.

Uso: python3 scripts/gen_icone_android.py   (precisa do Pillow)
"""
from pathlib import Path
from PIL import Image

RAIZ = Path(__file__).resolve().parent.parent
RES = RAIZ / "mc-android" / "res"
FUNDO = "#161823"  # a cor da borda do quadrado escuro da logo
DENSIDADES = {"mdpi": 1.0, "hdpi": 1.5, "xhdpi": 2.0, "xxhdpi": 3.0, "xxxhdpi": 4.0}

logo = Image.open(RAIZ / "docs" / "logo.png").convert("RGBA")

for nome, f in DENSIDADES.items():
    pasta = RES / f"mipmap-{nome}"
    pasta.mkdir(parents=True, exist_ok=True)
    comum = round(48 * f)
    logo.resize((comum, comum), Image.LANCZOS).save(pasta / "ic_launcher.png", optimize=True)
    camada = round(108 * f)
    lado = round(camada * 0.68)
    frente = Image.new("RGBA", (camada, camada), (0, 0, 0, 0))
    m = logo.resize((lado, lado), Image.LANCZOS)
    frente.paste(m, ((camada - lado) // 2, (camada - lado) // 2), m)
    frente.save(pasta / "ic_launcher_frente.png", optimize=True)

(RES / "mipmap-anydpi-v26").mkdir(parents=True, exist_ok=True)
(RES / "mipmap-anydpi-v26" / "ic_launcher.xml").write_text(
    '<?xml version="1.0" encoding="utf-8"?>\n'
    '<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">\n'
    '    <background android:drawable="@color/ic_fundo" />\n'
    '    <foreground android:drawable="@mipmap/ic_launcher_frente" />\n'
    '</adaptive-icon>\n'
)
(RES / "values").mkdir(parents=True, exist_ok=True)
(RES / "values" / "cores.xml").write_text(
    '<?xml version="1.0" encoding="utf-8"?>\n<resources>\n'
    f'    <color name="ic_fundo">{FUNDO}</color>\n</resources>\n'
)
print("mc-android/res: ícone adaptativo + PNG por densidade")
