"""Offline demo renderer for the dvd.step prototype.

Reads presets.json (exported from the prototype with resolved values), builds a synthetic
120 bpm loop (drums, stabs, a vowel lead) and runs it through the four layers in series,
using the same rhythm model as the prototype: rate, hits, span, ramp, gate, walk, chance.
Bars 1-2 stay dry so the effect is easy to hear.
"""
import json, sys, wave
import numpy as np

SR = 44100
BPM = 120
BEAT = SR * 60 / BPM
BARS = 8
N = int(BARS * 4 * BEAT)
DRY_BARS = 2
rng0 = np.random.default_rng(7)


# ---------------- source loop ----------------
def env(n, a, d):
    t = np.arange(n) / SR
    return np.minimum(1, t / max(a, 1e-4)) * np.exp(-t / d)


def lowpass(x, a):
    # one pole, vectorised enough for a few seconds of audio
    y = np.empty_like(x); s = 0.0
    for i in range(len(x)):
        s += a * (x[i] - s); y[i] = s
    return y


def source():
    out = np.zeros(N)
    t = np.arange(N) / SR
    def put(sig, at):
        i = int(at); j = min(N, i + len(sig)); out[i:j] += sig[:j - i]
    # kick
    n = int(0.45 * SR); tt = np.arange(n) / SR
    f = 45 + 95 * np.exp(-tt / 0.04)
    kick = np.sin(2 * np.pi * np.cumsum(f) / SR) * env(n, .001, .18) * 0.9
    # clap / snare
    m = int(0.25 * SR)
    noise = rng0.standard_normal(m)
    clap = np.diff(noise, prepend=0) * env(m, .002, .07) * 0.25
    # hat
    hn = int(0.06 * SR)
    hat = np.diff(np.diff(rng0.standard_normal(hn), prepend=0), prepend=0) * env(hn, .0005, .015) * 0.08
    for b in range(BARS * 4):
        put(kick, b * BEAT)
        if b % 2 == 1: put(clap, b * BEAT)
        put(hat, b * BEAT + BEAT / 2)
        put(hat * 0.5, b * BEAT + BEAT * 0.75)
    # chord stabs (A minor, F, C, G), band-limited saws
    chords = [[57, 60, 64, 67], [53, 57, 60, 64], [48, 55, 60, 64], [55, 59, 62, 67]]
    sn = int(BEAT * 0.4); st = np.arange(sn) / SR
    for bar in range(BARS):
        ch = chords[bar % 4]
        for pos in (0.5, 1.75, 2.5):
            stab = np.zeros(sn)
            for note in ch:
                f0 = 440 * 2 ** ((note - 69) / 12)
                for h in range(1, 12):
                    stab += np.sin(2 * np.pi * f0 * h * st) / h * (0.8 ** h)
            put(stab * env(sn, .003, .12) * 0.07, (bar * 4 + pos) * BEAT)
    # vowel lead: additive voice with formants, one phrase every 2 bars
    formants = {'a': [(800, 80), (1150, 90), (2900, 120)], 'o': [(450, 70), (800, 80), (2830, 100)],
                'e': [(400, 60), (2000, 100), (2550, 120)], 'u': [(325, 50), (700, 60), (2530, 120)]}
    phrase = [(0, 69, 1.0, 'a'), (1, 72, 0.5, 'o'), (1.5, 71, 0.5, 'e'), (2, 67, 1.5, 'a'), (3.5, 64, 0.5, 'u'),
              (4, 69, 0.75, 'o'), (4.75, 67, 0.75, 'e'), (5.5, 64, 2.0, 'a')]
    for rep in range(BARS // 2):
        for (pos, note, dur, v) in phrase:
            n = int(dur * BEAT); tt = np.arange(n) / SR
            f0 = 440 * 2 ** ((note - 69 - 12) / 12) * (1 + 0.006 * np.sin(2 * np.pi * 5.5 * tt) * np.minimum(1, tt / .3))
            ph = 2 * np.pi * np.cumsum(f0) / SR
            sig = np.zeros(n)
            base = f0.mean()
            for h in range(1, 40):
                fh = base * h
                if fh > 8000: break
                g = sum(np.exp(-0.5 * ((fh - F) / B) ** 2) * (1.0 / (k + 1)) for k, (F, B) in enumerate(formants[v]))
                g += 0.02 / h
                sig += np.sin(ph * h) * g
            e = np.minimum(1, tt / .03) * np.minimum(1, (dur * BEAT / SR - tt) / .06).clip(0, 1)
            put(sig * e * 0.09, (rep * 8 + pos) * BEAT)
    return out


# ---------------- helpers ----------------
def resample(seg, ratio, n):
    """read seg at speed ratio, return n samples (looping)."""
    if len(seg) < 2: return np.zeros(n)
    idx = (np.arange(n) * ratio) % (len(seg) - 1)
    i = idx.astype(int); f = idx - i
    return seg[i] * (1 - f) + seg[i + 1] * f


def get(x, a, b):
    """slice x[a:b] with zeros outside."""
    out = np.zeros(max(0, b - a))
    lo, hi = max(a, 0), min(b, len(x))
    if hi > lo: out[lo - a:hi - a] = x[lo:hi]
    return out


def granular(x, a, n, speed, ratio, g):
    """granular read starting at a: position advances at speed, grains pitched by ratio (causal window)."""
    g = max(64, int(g)); hop = g // 2
    out = np.zeros(n + g); w = np.hanning(g)
    for o in range(0, n, hop):
        pos = a + o * speed
        start = int(pos - g * ratio)
        grain = get(x, start, start + int(g * ratio) + 2)
        out[o:o + g] += resample(grain, ratio, g) * w
    return out[:n]


def hilbert_shift(seg, hz):
    n = len(seg); m = 1 << int(np.ceil(np.log2(n + 1)))
    X = np.fft.fft(seg, m); h = np.zeros(m); h[0] = 1; h[1:m // 2] = 2; h[m // 2] = 1
    an = np.fft.ifft(X * h)[:n]
    return np.real(an * np.exp(2j * np.pi * hz * np.arange(n) / SR))


def broken(x, a, n, vary, rng):
    p = int(SR * rng.uniform(0.004, 0.02))
    cyc = get(x, a - p, a)
    if np.abs(cyc).max() < 1e-4: cyc = np.sin(np.linspace(0, 2 * np.pi, p)) * 0.2
    wob = 1 + vary * 0.08 * np.sin(2 * np.pi * rng.uniform(3, 9) * np.arange(n) / SR)
    idx = np.cumsum(wob) % p
    y = cyc[idx.astype(int)]
    return np.tanh(y * 3) * 0.6


def fail(x, a, n, mode, vary, rng):
    if mode == 3: mode = int(rng.integers(0, 3))
    if mode == 0: return np.zeros(n)
    if mode == 1:
        j = int(rng.uniform(0.25, 4) * SR)
        return get(x, a - j, a - j + n)
    return broken(x, a, n, vary, rng)


def pick(rng, v):
    """number from [lo, hi]."""
    return float(rng.uniform(v[0], v[1])) if v[1] > v[0] else float(v[0])


# ---------------- one layer ----------------
def layer(x, L, g, seed):
    y = x.copy()
    if not L['on'] or not L['steps']: return y
    step = L['beats'] * BEAT
    fade = 96
    n_steps = int(N / step) + 1
    for n in range(n_steps):
        pos = n % L['len']
        s = L['steps'].get(str(pos))
        if not s: continue
        rng = np.random.default_rng(seed * 100003 + n)
        p = s['p']; fx = s['fx']
        P = {}
        for k, v in p.items():
            if isinstance(v, list) and k in ('rate', 'win', 'size', 'grain'):
                P[k] = v[int(rng.integers(0, len(v)))]
            elif isinstance(v, list): P[k] = pick(rng, v)
            else: P[k] = v
        span = 1 + round(P['span'] * 15)
        W = span * step
        hits = np.inf if P['hits'] > .97 else 1 + round(P['hits'] * 15)
        iv = W if hits == 1 else P['rate'] * BEAT
        iv0 = iv
        ramp = (P['ramp'] - .5) * 2; gate = .05 + P['gate'] * .95; walk = (P['walk'] - .5) * 2
        s0 = int(n * step)
        t = 0.0; k = 0
        tries = round(P.get('tries', 1) * 32) if fx == 'rep' else 0
        failed = False
        fmode = P.get('mode', 3)
        if fmode == 3 and fx == 'rep': fmode = int(rng.integers(0, 3))
        while t < W - 1 and k < hits and k < 256:
            a = s0 + int(t); ln = int(min(iv * gate, W - t))
            if a >= N: break
            ln = min(ln, N - a)
            if ln > 8 and rng.random() < P['chance']:
                seg = effect(x, fx, P, a, ln, s0, int(iv0), k, walk, rng, tries, fmode)
                # crossfade into and out of the hit
                f = min(fade, ln // 2)
                r = np.ones(ln); r[:f] = np.linspace(0, 1, f); r[ln - f:] = np.linspace(1, 0, f)
                y[a:a + ln] = y[a:a + ln] * (1 - r) + seg * r
            t += iv; k += 1
            iv = max(iv * (1 - ramp * .25), BEAT / 32)
    return y


def effect(x, fx, P, a, n, s0, slen, k, walk, rng, tries, fmode):
    if fx == 'rep':
        if tries and k >= tries:
            return fail(x, a, n, fmode, 0.6, rng)
        semis = (P['drift'] - .5) * 24 * k / 8 + walk * k
        content = get(x, s0, s0 + max(slen, 64))
        gain = (1 - P['decay'] * 0.6) ** k
        return resample(content, 2 ** (semis / 12), n) * gain
    if fx == 'rev':
        win = int(P['win'] * BEAT)
        speed = 2 ** ((P['speed'] - .5) * 2)
        content = get(x, a - win, a)[::-1]
        return resample(content, speed, n)
    if fx == 'pit':
        semis = (P['semi'] - .5) * 24 + walk * 2 * k
        return granular(x, a, n, 1.0, 2 ** (semis / 12), P['grain'] * SR)
    if fx == 'str':
        sp = 0 if P['speed'] > .99 else 1 - P['speed']
        sp = max(0, sp - walk * .1 * k)
        return granular(x, a, n, sp, 1.0, P['grain'] * SR)
    if fx == 'shf':
        v = (P['hz'] - .5) * 2
        hz = np.sign(v) * v * v * 1000 + walk * 60 * k
        pad = 2048
        seg = get(x, a - pad, a + n)
        return hilbert_shift(seg, hz)[pad:]
    if fx == 'gli':
        size = max(64, int(P['size'] * BEAT))
        out = get(x, a, a + n)
        for c in range(0, n, size):
            if rng.random() < min(1, P['dens'] + walk * .1 * k):
                j = int(rng.uniform(size, SR))
                ch = get(x, a - j, a - j + size)
                if rng.random() < P['rev']: ch = ch[::-1]
                ch = ch * np.minimum(1, np.minimum(np.arange(size), np.arange(size)[::-1]) / 32)
                out[c:c + size] = ch[:len(out[c:c + size])]
        return out
    if fx == 'err':
        seg = get(x, a, a + n)
        bits = 16 - np.clip(P['bits'] + walk * .1 * k, 0, 1) * 12
        q = 2 ** (bits - 1)
        seg = np.round(seg * q) / q
        hold = 1 + round(P['hold'] ** 2 * 24)
        seg = np.repeat(seg[::hold], hold)[:n]
        blk = int(.01 * SR)
        for b in range(0, n, blk):
            if rng.random() < P['drop'] * .5: seg[b:b + blk] = 0
        flips = rng.random(n) < P['flip'] * .002
        seg[flips] = np.sign(rng.standard_normal(flips.sum())) * .6
        return seg
    if fx == 'dis':
        seg = get(x, a, a + n)
        d = 1 + np.clip(P['drive'] + walk * .1 * k, 0, 1) * 30
        y = (1 - P['fold']) * np.tanh(seg * d) + P['fold'] * np.sin(seg * d * 1.5)
        r_in = np.sqrt(np.mean(seg ** 2) + 1e-9); r_out = np.sqrt(np.mean(y ** 2) + 1e-9)
        return y * min(1.5, r_in / r_out)
    if fx == 'fail':
        return fail(x, a, n, P['mode'], P['vary'], rng)
    return get(x, a, a + n)


def write(path, y):
    y = np.clip(y, -1, 1)
    with wave.open(path, 'wb') as w:
        w.setnchannels(1); w.setsampwidth(2); w.setframerate(SR)
        w.writeframes((y * 32767).astype('<i2').tobytes())


if __name__ == '__main__':
    presets = json.load(open(sys.argv[1])); outdir = sys.argv[2]
    names = sys.argv[3:] or list(presets)
    src = source()
    norm = 0.89 / np.abs(src).max()
    src *= norm
    write(f'{outdir}/dry.wav', src)
    dry_n = int(DRY_BARS * 4 * BEAT)
    for name in names:
        if name == 'Init': continue
        y = src.copy()
        for li, L in enumerate(presets[name]['L']):
            y = layer(y, L, presets[name]['g'], li + 1)
        mix = np.ones(N); mix[:dry_n] = 0; mix[dry_n:dry_n + 256] = np.linspace(0, 1, 256)
        out = src * (1 - mix) + y * mix
        out *= min(1, 0.95 / np.abs(out).max())
        slug = name.lower().split(' ')[0] if ' ' not in name or name.startswith('Polymeter') else name.lower().replace(' ', '-')
        write(f'{outdir}/{slug}.wav', out)
        print(name, '->', slug, 'peak', round(float(np.abs(out).max()), 3))
