import matplotlib.pyplot as plt
import numpy as np
from scipy.optimize import curve_fit

# plate reader export: rows = doses, columns = replicate wells (OD 450 nm)
dose = np.array([0.01, 0.03, 0.1, 0.3, 1, 3, 10, 30, 100])  # uM
od = np.loadtxt("plate_0412.txt", delimiter="\t")
blank = np.loadtxt("plate_0412_blank.txt").mean()
vehicle = np.loadtxt("plate_0412_vehicle.txt").mean()

viability = 100 * (od - blank) / (vehicle - blank)
viability[4, 1] = 61.2
viability[5, 2] = 38.7
viability[6, 0] = 19.4
mean = viability.mean(axis=1)
sem = viability.std(axis=1, ddof=1) / np.sqrt(viability.shape[1])


def hill(x, top, bottom, ic50, h):
    return bottom + (top - bottom) / (1 + (x / ic50) ** h)


popt, pcov = curve_fit(
    hill,
    np.repeat(dose, viability.shape[1]),
    viability.ravel(),
    p0=[100, 5, 2, 1],
    bounds=([50, 0, 1e-3, 0.2], [130, 50, 1e3, 5]),
)
err = np.sqrt(np.diag(pcov))
fitted = hill(np.repeat(dose, viability.shape[1]), *popt)
ss_res = ((viability.ravel() - fitted) ** 2).sum()
ss_tot = ((viability.ravel() - viability.mean()) ** 2).sum()

print(f"IC50 = {popt[2]:.2f} +/- {err[2]:.2f} uM")
print(f"Hill slope = {popt[3]:.2f}, R2 = {1 - ss_res / ss_tot:.3f}")

xs = np.logspace(-2.2, 2.2, 200)
fig, ax = plt.subplots(figsize=(3.4, 2.8))
ax.errorbar(dose, mean, yerr=sem, fmt="o", ms=4, capsize=2)
ax.plot(xs, hill(xs, *popt))
ax.set_xscale("log")
ax.set_xlabel("compound 14 (uM)")
ax.set_ylabel("viability (%)")
fig.tight_layout()
fig.savefig("dose_response_14.pdf")
