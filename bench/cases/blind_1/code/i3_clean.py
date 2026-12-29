"""Nuclei counting on held-out histology tiles (threshold + watershed on U-Net maps)."""
from pathlib import Path

import numpy as np
import pandas as pd
from scipy import ndimage as ndi
from skimage.feature import peak_local_max
from skimage.measure import label
from skimage.segmentation import watershed

PROB_DIR = Path("outputs/nuclei/test")
COUNTS = pd.read_csv("annotations/test_counts.csv", index_col="tile")

THRESH = 0.5
MIN_DIST = 6


def count_nuclei(prob, thresh, min_dist):
    mask = ndi.binary_opening(prob > thresh, iterations=1)
    dist = ndi.distance_transform_edt(mask)
    peaks = peak_local_max(dist, min_distance=min_dist, labels=label(mask))
    markers = np.zeros(prob.shape, dtype=int)
    markers[tuple(peaks.T)] = np.arange(1, len(peaks) + 1)
    return int(watershed(-dist, markers, mask=mask).max())


rows = []
for path in sorted(PROB_DIR.glob("tile_*.npy")):
    prob = np.load(path)
    n = count_nuclei(prob, THRESH, MIN_DIST)
    rows.append({"tile": path.stem, "pred": n, "true": int(COUNTS.loc[path.stem, "nuclei"])})

res = pd.DataFrame(rows).set_index("tile")
res["err"] = res["pred"] - res["true"]
mape = 100 * (res["err"].abs() / res["true"].clip(lower=1)).mean()
r = np.corrcoef(res["pred"], res["true"])[0, 1]

print(res.to_string())
print(f"MAE  {res['err'].abs().mean():.2f}")
print(f"MAPE {mape:.1f}%")
print(f"r    {r:.3f}  (n = {len(res)} tiles)")
res.to_csv("outputs/nuclei/test_counts_pred.csv")
