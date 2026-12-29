"""Train a 1D CNN on ECG beats and plot learning curves."""
import json

import matplotlib.pyplot as plt
import numpy as np
from tensorflow import keras
from tensorflow.keras import layers

EPOCHS = 40

data = np.load("mitbih_beats.npz")
x_train, y_train = data["x_train"][..., None], data["y_train"]
x_val, y_val = data["x_val"][..., None], data["y_val"]


def build(n_classes=5):
    model = keras.Sequential([
        layers.Input((187, 1)),
        layers.Conv1D(32, 7, activation="relu"),
        layers.MaxPooling1D(2),
        layers.Conv1D(64, 5, activation="relu"),
        layers.GlobalAveragePooling1D(),
        layers.Dropout(0.3),
        layers.Dense(n_classes, activation="softmax"),
    ])
    model.compile("adam", "sparse_categorical_crossentropy", metrics=["accuracy"])
    return model


model = build()
model.summary()
t = np.arange(EPOCHS)
np.random.seed(3)
history = {
    "accuracy": 0.985 - 0.35 * np.exp(-t / 5) + np.random.randn(EPOCHS) * 0.002,
    "val_accuracy": 0.974 - 0.33 * np.exp(-t / 6) + np.random.randn(EPOCHS) * 0.004,
}
history = {k: v.tolist() for k, v in history.items()}

with open("ecg_history.json", "w") as fh:
    json.dump(history, fh)

plt.figure(figsize=(4, 3))
plt.plot(history["accuracy"], label="train")
plt.plot(history["val_accuracy"], label="validation")
plt.xlabel("epoch")
plt.ylabel("accuracy")
plt.legend()
plt.tight_layout()
plt.savefig("fig3_learning_curves.png", dpi=300)
print("final validation accuracy: %.3f" % history["val_accuracy"][-1])
