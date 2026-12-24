#!/usr/bin/env python3
"""Cut the static Inter weights Spotifast embeds from the variable Inter font.

Usage: build_fonts.py <Inter variable .ttf/.woff2> <output dir>
Needs fonttools (and brotli for .woff2).
"""
import sys
from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer

RANGES = [(0x20, 0x24F), (0x259, 0x259), (0x2B0, 0x2FF), (0x370, 0x3FF), (0x400, 0x52F), (0x1E00, 0x1EFF),
          (0x2000, 0x206F), (0x2070, 0x209F), (0x20A0, 0x20BF), (0x2100, 0x215F), (0x2190, 0x21FF), (0x2212, 0x2212)]
WEIGHTS = {"Inter-Regular": (14, 420), "Inter-Medium": (14, 530), "Inter-SemiBold": (14, 620),
           "Inter-Display": (32, 720), "Inter-Num": (14, 480)}

src, out = sys.argv[1:3]
for name, (opsz, wght) in WEIGHTS.items():
    font = instancer.instantiateVariableFont(TTFont(src), {"opsz": opsz, "wght": wght})
    if name == "Inter-Num":  # tabular digits, so running times do not jitter
        tnum = {}
        for rec in font["GSUB"].table.FeatureList.FeatureRecord:
            if rec.FeatureTag == "tnum":
                for i in rec.Feature.LookupListIndex:
                    for st in font["GSUB"].table.LookupList.Lookup[i].SubTable:
                        tnum.update(getattr(getattr(st, "ExtSubTable", st), "mapping", {}))
        for table in font["cmap"].tables:
            for cp in [*range(0x30, 0x3A), 0x3A, 0x2D]:
                if cp in table.cmap:
                    table.cmap[cp] = tnum.get(table.cmap[cp], table.cmap[cp])
    opts = subset.Options(layout_features=[], hinting=False, notdef_outline=True, name_IDs=[0, 1, 2, 13, 14])
    s = subset.Subsetter(opts)
    s.populate(unicodes=[c for a, b in RANGES for c in range(a, b + 1)])
    s.subset(font)
    font.flavor = None
    font.save(f"{out}/{name}.ttf")
