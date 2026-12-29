"""dev/test assignment: first byte of sha256(id), even = dev, odd = test."""
import hashlib
def split(i): return "dev" if hashlib.sha256(str(i).encode()).digest()[0] % 2 == 0 else "test"
