"""Rebuild the Paper artwork with NumPy and Pillow. Only iconutil needs macOS.

Adapted from FTLL Desktop's brand.py, attractor.py, icons.py and sand.py.
The wordmark is the original Space Grotesk mask. App text uses Geist.
"""

import subprocess
import sys
import tempfile
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parents[1]
ASSETS = ROOT / "native/crates/ftll-design/assets"
OUT = ASSETS / "brand"
SG = ASSETS / "fonts/SpaceGrotesk-Variable.ttf"
RAMP = np.array(
    [
        (255, 255, 255),
        (143, 184, 255),
        (24, 34, 110),
        (20, 20, 30),
        (255, 95, 162),
        (255, 178, 36),
    ],
    float,
)


def bayer(n=4):
    b = np.array([[0, 2], [3, 1]])
    while b.shape[0] < n:
        b = np.block([[4 * b, 4 * b + 2], [4 * b + 3, 4 * b + 1]])
    return (b + 0.5) / b.size


def T(h, w):
    t = bayer(4)
    return np.tile(t, (h // 4 + 1, w // 4 + 1))[:h, :w]


def quant(pos, mask):
    h, w = pos.shape
    k = np.clip(np.floor(pos + T(h, w) - 0.5).astype(int), 0, 5)
    rgba = np.zeros((h, w, 4), np.uint8)
    rgba[..., :3] = RAMP[k]
    rgba[..., 3] = np.where(mask, 255, 0)
    return rgba


def env_pos(ry):
    """Reflected-vector y -> position on the chrome ramp: sky, a hard horizon, then sunset."""
    sky = (1 - np.clip(ry, 0, 1)) * 2.0
    ground = 3.0 + np.clip(-ry, 0, 1) ** 0.7 * 2.0
    hor = 2.0 + (np.clip(-ry, 0, 0.06) / 0.06)
    return np.where(ry >= 0, sky, np.where(ry > -0.06, hor, ground))


# ---------- wordmark (the picked 02) ----------
def wordmark(size=92, pad=6, shadow=True):
    f = ImageFont.truetype(SG, size)
    f.set_variation_by_axes([700])
    d0 = ImageDraw.Draw(Image.new("L", (10, 10)))
    l, t, r, b = d0.textbbox((0, 0), "FTLL", font=f)
    w, h = r - l + pad * 2 + 4, b - t + pad * 2 + 4
    m = Image.new("L", (w, h), 0)
    d = ImageDraw.Draw(m)
    d.fontmode = "1"
    d.text((pad - l, pad - t), "FTLL", font=f, fill=255)
    m = np.array(m) > 127
    ys = np.where(m.any(1))[0]
    yy = np.mgrid[0:h, 0:w][0].astype(float)
    v = (yy - ys.min()) / (ys.max() - ys.min())
    pos = np.select(
        [v < 0.48, v < 0.53, True],
        [v / 0.48 * 2, 2 + (v - 0.48) / 0.05, 3 + (v - 0.53) / 0.47 * 2],
    )
    rgba = quant(pos, m)
    if shadow:
        sh = np.roll(np.roll(m, 3, 0), 3, 1) & ~m & (T(h, w) < 0.5)
        rgba[sh] = (54, 58, 66, 255)
    return rgba


def render(P, N, size, zoom, tilt=(-55, 120), spec=True):
    def rot(ax, th):
        c, s = np.cos(th), np.sin(th)
        return {
            "x": np.array([[1, 0, 0], [0, c, -s], [0, s, c]]),
            "y": np.array([[c, 0, s], [0, 1, 0], [-s, 0, c]]),
            "z": np.array([[c, -s, 0], [s, c, 0], [0, 0, 1]]),
        }[ax]

    M = (
        rot("x", np.radians(tilt[0]))
        @ rot("y", np.radians(-8))
        @ rot("z", np.radians(tilt[1]))
    )
    P = P @ M.T
    N = N @ M.T
    S = 3
    R = size * S
    cam = 3.8
    zc = cam - P[..., 2]
    sx = R / 2 + P[..., 0] * zoom * R * cam / zc / 3
    sy = R / 2 - P[..., 1] * zoom * R * cam / zc / 3
    V = -P.copy()
    V[..., 2] += cam
    V /= np.linalg.norm(V, axis=-1, keepdims=True)
    facing = (N * V).sum(-1)
    N = np.where(facing[..., None] < 0, -N, N)
    Rv = 2 * (N * V).sum(-1)[..., None] * N - V
    pos = env_pos(Rv[..., 1] * 0.92 + 0.08)
    if spec:
        L = np.array([-0.45, 0.6, 0.66])
        L /= np.linalg.norm(L)
        hl = np.clip((Rv * L).sum(-1), 0, 1) ** 40
        pos = np.where(hl > 0.5, 0.0, pos)
    ix = np.round(sx).astype(int).ravel()
    iy = np.round(sy).astype(int).ravel()
    ok = (ix >= 0) & (ix < R) & (iy >= 0) & (iy < R)
    z = zc.ravel()[ok]
    o = np.argsort(-z)
    img = np.full((R, R), -1.0)
    img[iy[ok][o], ix[ok][o]] = pos.ravel()[ok][o]
    # downsample: majority of coverage, mean of pos
    cov = (img >= 0).reshape(size, S, size, S).mean((1, 3))
    val = np.where(img >= 0, img, 0).reshape(size, S, size, S).sum((1, 3))
    cnt = (img >= 0).reshape(size, S, size, S).sum((1, 3))
    pos_s = val / np.maximum(cnt, 1)
    return quant(pos_s, cov > 0.4)


def mobius(n=3000, m=300, w=0.5):
    u = np.linspace(0, 2 * np.pi, n, endpoint=False)
    v = np.linspace(-1, 1, m)
    U, V = np.meshgrid(u, v, indexing="ij")
    P = np.stack(
        [
            (1 + w * V * np.cos(U / 2)) * np.cos(U),
            (1 + w * V * np.cos(U / 2)) * np.sin(U),
            w * V * np.sin(U / 2),
        ],
        -1,
    )
    du = np.roll(P, -1, 0) - np.roll(P, 1, 0)
    dv = np.gradient(P, axis=1)
    N = np.cross(du, dv)
    return P, N / (np.linalg.norm(N, axis=-1, keepdims=True) + 1e-9)


def beta_icon(sym, size=256):
    yy, xx = np.mgrid[0:size, 0:size].astype(float)
    n = 5
    sq = (
        np.abs((xx - size / 2) / (size * 0.45)) ** n
        + np.abs((yy - size / 2) / (size * 0.45)) ** n
    ) <= 1
    base = np.zeros((size, size, 4), np.uint8)
    base[sq] = (11, 12, 14, 255)
    g = np.clip(1 - yy / size, 0, 1) ** 2 * 0.24
    t8 = np.tile(bayer(8), (size // 8 + 1, size // 8 + 1))[:size, :size]
    dots = sq & (g > t8) & ((xx.astype(int) % 2 == 0) & (yy.astype(int) % 2 == 0))
    base[dots] = (52, 66, 118, 255)
    rim = sq & ~(
        (
            np.abs((xx - size / 2) / (size * 0.45 - 1.5)) ** n
            + np.abs((yy - size / 2) / (size * 0.45 - 1.5)) ** n
        )
        <= 1
    )
    base[rim] = (54, 59, 66, 255)
    s = Image.fromarray(sym).resize((int(size * 0.72), int(size * 0.72)), Image.NEAREST)
    im = Image.fromarray(base)
    im.alpha_composite(
        s, ((size - s.width) // 2, (size - s.height) // 2 + round(size / 64))
    )
    return im


def lorenz(n, dt=0.006):
    x, y, z = 0.1, 0.0, 0.0
    pts = np.empty((n, 3))
    for i in range(n + 600):
        dx = 10 * (y - x)
        dy = x * (28 - z) - y
        dz = x * y - 8 / 3 * z
        x += dx * dt
        y += dy * dt
        z += dz * dt
        if i >= 600:
            pts[i - 600] = (x, y, z)
    return pts


def ramp_mask(mask, ramp):
    h, w = mask.shape
    yy = np.mgrid[0:h, 0:w][0].astype(float)
    ys = np.where(mask.any(1))[0]
    v = (yy - ys.min()) / max(1, ys.max() - ys.min())
    pos = np.select(
        [v < 0.48, v < 0.53, True],
        [v / 0.48 * 2, 2 + (v - 0.48) / 0.05, 3 + (v - 0.53) / 0.47 * 2],
    )
    T = np.tile(bayer(4), (h // 4 + 1, w // 4 + 1))[:h, :w]
    k = np.clip(np.floor(pos + T - 0.5).astype(int), 0, 5)
    out = np.zeros((h, w, 4), np.uint8)
    out[..., :3] = ramp[k]
    out[..., 3] = np.where(mask, 255, 0)
    return out


def orbit_mask(size, n=1800, width=2.2, ss=4):
    p = lorenz(n)
    x, z = p[:, 0], p[:, 2]
    x = (x - x.min()) / (x.max() - x.min())
    z = (z - z.min()) / (z.max() - z.min())
    S = size * ss
    pad = 0.08
    asp = 0.86
    px = S * (pad + x * (1 - 2 * pad))
    py = S * (1 - pad - z * (1 - 2 * pad) * asp) - S * (1 - asp) / 2 * (1 - 2 * pad)
    im = Image.new("L", (S, S), 0)
    ImageDraw.Draw(im).line(
        list(zip(px, py)), fill=255, width=max(1, int(width * ss)), joint="curve"
    )
    return np.array(im.resize((size, size), Image.BOX)) > 110


def wings_mask(size, width, ss=8):
    S = size * ss
    im = Image.new("L", (S, S), 0)
    d = ImageDraw.Draw(im)
    t = np.linspace(0, 2 * np.pi, 400)
    for sgn in (-1, 1):
        a = np.radians(-34 * sgn)
        ex, ey = 0.25 * np.cos(t), 0.19 * np.sin(t)
        x = 0.5 + sgn * 0.2 + ex * np.cos(a) - ey * np.sin(a)
        y = 0.5 + ex * np.sin(a) + ey * np.cos(a)
        d.line(
            list(zip(x * S, y * S)) + [(x[0] * S, y[0] * S)],
            fill=255,
            width=int(width * ss),
        )
    return np.array(im.resize((size, size), Image.BOX)) > 100


def symbol_mask(px):
    if px >= 96:
        return orbit_mask(px, 1800, 2.2 * px / 112)
    if px >= 48:
        return wings_mask(px, 3.0 * px / 64)
    return wings_mask(px, max(1.3, 2.0 * px / 32))


def icon(
    size,
    ramp=RAMP,
    bg=(11, 12, 14),
    dots=(52, 66, 118),
    rim=(54, 59, 66),
    squircle=True,
    frac=0.74,
):
    yy, xx = np.mgrid[0:size, 0:size].astype(float)
    n = 5
    r = size * (0.45 if squircle else 0.5)
    sq = (
        (
            np.abs((xx - size / 2 + 0.5) / r) ** n
            + np.abs((yy - size / 2 + 0.5) / r) ** n
        )
        <= 1
        if squircle
        else np.ones((size, size), bool)
    )
    base = np.zeros((size, size, 4), np.uint8)
    base[sq] = (*bg, 255)
    if size >= 48:
        g = np.clip(1 - yy / size, 0, 1) ** 2 * 0.24
        t8 = np.tile(bayer(8), (size // 8 + 1, size // 8 + 1))[:size, :size]
        dd = sq & (g > t8) & ((xx.astype(int) % 2 == 0) & (yy.astype(int) % 2 == 0))
        base[dd] = (*dots, 255)
    if squircle and size >= 32:
        r2 = r - max(1.0, size / 170)
        inner = (
            np.abs((xx - size / 2 + 0.5) / r2) ** n
            + np.abs((yy - size / 2 + 0.5) / r2) ** n
        ) <= 1
        base[sq & ~inner] = (*rim, 255)
    sp = round(size * frac)
    sym = ramp_mask(symbol_mask(sp), ramp)
    im = Image.fromarray(base)
    im.alpha_composite(
        Image.fromarray(sym), ((size - sp) // 2, (size - sp) // 2 + size // 40)
    )
    return im


def launch():
    # Keep the original grain positions and palette index. The vertex shader
    # computes the flight in points on this 720 by 450 grid.
    W, H = 720, 450
    rng = np.random.default_rng(11)

    p = lorenz(400000, dt=0.004)
    tx = W / 2 + p[:, 0] * 15.5
    ty = H * 1.08 - p[:, 2] * 10.2 - 30
    ok = (tx >= 0) & (tx < W) & (ty >= 0) & (ty < H)
    tx, ty = tx[ok], ty[ok]
    # keep one grain per occupied target cell, weighted by density so the final frame matches the field
    idx = rng.choice(len(tx), size=min(150000, len(tx)), replace=False)
    tx, ty = tx[idx], ty[idx]
    # colour: blue to pink to sodium by target height, decided once per grain with ordered dither
    ys0, ys1 = ty.min(), ty.max()
    v = (ty - ys0) / (ys1 - ys0)
    T4 = bayer(4)
    thr = T4[(ty.astype(int)) % 4, (tx.astype(int)) % 4]
    k = np.where(
        v < 0.42,
        np.where(thr < v / 0.42, 1, 0),
        np.where(
            v < 0.72,
            np.where(thr < (v - 0.42) / 0.30, 4, 1),
            np.where(thr < (v - 0.72) / 0.28, 5, 4),
        ),
    )
    # Five fractional bits on x and y. Two bits select white, blue, pink or gold.
    color = np.searchsorted([0, 1, 4, 5], k)
    words = (tx * 32).astype(int) | ((ty * 32).astype(int) << 15) | (color << 30)
    words.astype("<u4").tofile(OUT / "sand.bin")


def write_iconset(name, art):
    with tempfile.TemporaryDirectory() as tmp:
        folder = Path(tmp) / (name + ".iconset")
        folder.mkdir()
        for size in [16, 32, 128, 256, 512]:
            for scale in [1, 2]:
                pixels = size * scale
                suffix = "@2x" if scale == 2 else ""
                original = art[min(pixels, 256)]
                original.resize((pixels, pixels), Image.NEAREST).save(
                    folder / f"icon_{size}x{size}{suffix}.png"
                )
        path = ROOT / "native/apps/desktop/assets" / (name + ".icns")
        subprocess.run(["iconutil", "-c", "icns", folder, "-o", path], check=True)


if __name__ == "__main__":
    OUT.mkdir(exist_ok=True)
    for name, mask in [("wordmark", wordmark()), ("wordmark-small", wordmark(40, 4))]:
        im = Image.fromarray(mask)
        im.resize((im.width * 2, im.height * 2), Image.NEAREST).save(
            OUT / (name + ".png")
        )
    for size, mask in [
        (112, orbit_mask(112)),
        (64, wings_mask(64, 3)),
        (32, wings_mask(32, 2)),
        (16, wings_mask(16, 1.5)),
    ]:
        Image.fromarray(ramp_mask(mask, RAMP)).save(OUT / f"lorenz-{size}.png")
    sizes = [16, 32, 64, 128, 256]
    normal = {s: icon(s) for s in sizes}
    ribbon = render(*mobius(), 112, 1.0)
    beta = {s: beta_icon(ribbon, s) for s in sizes}
    normal[256].save(OUT / "app.png")
    beta[256].save(OUT / "beta.png")
    launch()
    if sys.platform == "darwin":
        write_iconset("AppIcon", normal)
        write_iconset("BetaIcon", beta)
