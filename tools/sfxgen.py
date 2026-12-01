#!/usr/bin/env python3
"""Tiny bfxr-style 8-bit sound generator. Run: python3 tools/sfxgen.py
Writes assets/audio/*.wav (mono, 22.05 kHz, 8-bit-crushed 16-bit PCM)."""
import math, random, struct, wave, os

SR = 22050
OUT = os.path.join(os.path.dirname(__file__), "..", "assets", "audio")


def synth(wave_type="square", freq=440.0, slide=0.0, dslide=0.0, duty=0.5,
          duty_sweep=0.0, attack=0.0, sustain=0.1, decay=0.1, punch=0.0,
          vib_depth=0.0, vib_speed=0.0, arp_time=None, arp_mult=1.0,
          lowpass=1.0, volume=0.5, seed=1, repeat=None, crush=True):
    rnd = random.Random(seed)
    n = int((attack + sustain + decay) * SR)
    out = []
    phase = 0.0
    f = freq
    df = slide
    noise_val = rnd.uniform(-1, 1)
    lp = 0.0
    for i in range(n):
        t = i / SR
        if repeat and i and i % int(repeat * SR) == 0:
            f, df = freq, slide
        if arp_time is not None and abs(t - arp_time) < 0.5 / SR:
            f *= arp_mult
        df += dslide / SR
        f = max(20.0, f * (1.0 + df / SR))
        fv = f * (1.0 + vib_depth * math.sin(2 * math.pi * vib_speed * t))
        prev = phase
        phase = (phase + fv / SR) % 1.0
        d = min(0.95, max(0.05, duty + duty_sweep * t))
        if wave_type == "square":
            s = 1.0 if phase < d else -1.0
        elif wave_type == "saw":
            s = 2.0 * phase - 1.0
        elif wave_type == "tri":
            s = 4.0 * abs(phase - 0.5) - 1.0
        elif wave_type == "sine":
            s = math.sin(2 * math.pi * phase)
        else:  # noise, re-rolled once per cycle so pitch still matters
            if phase < prev:
                noise_val = rnd.uniform(-1, 1)
            s = noise_val
        # envelope
        if t < attack:
            env = t / attack if attack > 0 else 1.0
        elif t < attack + sustain:
            env = 1.0 + punch * (1.0 - (t - attack) / sustain) if sustain > 0 else 1.0
        else:
            env = max(0.0, 1.0 - (t - attack - sustain) / decay) if decay > 0 else 0.0
        lp += (s - lp) * lowpass
        out.append(lp * env * volume)
    return out


def mix(*tracks):
    n = max(len(t) for t in tracks)
    return [sum(t[i] for t in tracks if i < len(t)) for i in range(n)]


def offset(track, secs):
    return [0.0] * int(secs * SR) + track


def write(name, data, crush=True):
    os.makedirs(OUT, exist_ok=True)
    with wave.open(os.path.join(OUT, name + ".wav"), "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(SR)
        frames = bytearray()
        for s in data:
            s = max(-1.0, min(1.0, s))
            if crush:
                s = round(s * 24) / 24  # 8-bit-ish grit
            frames += struct.pack("<h", int(s * 32000))
        w.writeframes(bytes(frames))
    print("wrote", name)


# --- Player -----------------------------------------------------------------
# Swing: short noise whoosh with a falling pitch.
write("swing", synth("noise", 2200, slide=-9.0, attack=0.0, sustain=0.03, decay=0.09,
                     lowpass=0.55, volume=0.35, seed=3))
# Heavy swing for the finisher.
write("swing_heavy", mix(
    synth("noise", 1500, slide=-7.0, sustain=0.05, decay=0.16, lowpass=0.45, volume=0.4, seed=4),
    synth("square", 180, slide=-4.0, duty=0.3, sustain=0.04, decay=0.12, volume=0.18)))
# Hit: punchy square blip + noise crunch.
write("hit", mix(
    synth("square", 520, slide=-14.0, duty=0.35, sustain=0.03, decay=0.08, punch=0.8, volume=0.35),
    synth("noise", 900, slide=-6.0, sustain=0.02, decay=0.07, volume=0.35, seed=7)))
# Finisher hit: lower, longer, crunchier.
write("hit_heavy", mix(
    synth("square", 300, slide=-10.0, duty=0.4, sustain=0.05, decay=0.2, punch=1.0, volume=0.4),
    synth("noise", 600, slide=-4.0, sustain=0.04, decay=0.22, volume=0.45, seed=8),
    offset(synth("square", 900, slide=-20.0, duty=0.2, sustain=0.01, decay=0.05, volume=0.2), 0.01)))
# Parry: bright two-note "ting" arpeggio.
write("parry", mix(
    synth("square", 880, duty=0.25, sustain=0.05, decay=0.22, punch=0.6, arp_time=0.04,
          arp_mult=1.5, volume=0.3),
    synth("tri", 1760, sustain=0.02, decay=0.25, arp_time=0.04, arp_mult=1.5, volume=0.25)))
# Block: dull thud.
write("block", mix(
    synth("square", 160, slide=-3.0, duty=0.5, sustain=0.03, decay=0.09, lowpass=0.3, volume=0.45),
    synth("noise", 400, sustain=0.01, decay=0.06, lowpass=0.4, volume=0.3, seed=11)))
# Parry whiff (pressing Q): tiny high click.
write("parry_start", synth("square", 1400, slide=-5.0, duty=0.2, sustain=0.01, decay=0.04, volume=0.15))
# Shift: rising noise whoosh with a square chirp.
write("shift", mix(
    synth("noise", 500, slide=12.0, sustain=0.03, decay=0.1, lowpass=0.5, volume=0.3, seed=12),
    synth("square", 300, slide=18.0, duty=0.2, sustain=0.02, decay=0.07, volume=0.12)))
# Player hurt: harsh descending buzz.
write("hurt", mix(
    synth("saw", 420, slide=-8.0, sustain=0.05, decay=0.18, punch=0.5, volume=0.35),
    synth("noise", 700, slide=-5.0, sustain=0.03, decay=0.12, volume=0.3, seed=13)))
# Lock on: two quick rising beeps.
write("lock", mix(
    synth("square", 660, duty=0.25, sustain=0.035, decay=0.02, volume=0.2),
    offset(synth("square", 990, duty=0.25, sustain=0.04, decay=0.05, volume=0.2), 0.06)))
write("unlock", mix(
    synth("square", 990, duty=0.25, sustain=0.03, decay=0.02, volume=0.15),
    offset(synth("square", 660, duty=0.25, sustain=0.03, decay=0.05, volume=0.15), 0.05)))
# Player death: long falling saw + noise.
write("death", mix(
    synth("saw", 400, slide=-2.5, sustain=0.3, decay=0.6, vib_depth=0.05, vib_speed=12, volume=0.35),
    synth("noise", 300, slide=-1.5, sustain=0.2, decay=0.7, lowpass=0.35, volume=0.4, seed=14)))

# --- Enemy ------------------------------------------------------------------
# Telegraph: rising warble.
write("charge", synth("square", 300, slide=6.0, duty=0.3, sustain=0.35, decay=0.08,
                      vib_depth=0.08, vib_speed=30, volume=0.14))
# Shoot: classic pew.
write("shoot", synth("square", 1100, slide=-22.0, duty=0.3, duty_sweep=0.8, sustain=0.03,
                     decay=0.1, volume=0.22))
# Enemy explode.
write("explode", mix(
    synth("noise", 260, slide=-2.0, sustain=0.08, decay=0.45, punch=1.0, lowpass=0.6, volume=0.55, seed=21),
    synth("square", 120, slide=-3.0, duty=0.5, sustain=0.06, decay=0.3, volume=0.25)))
# Deflected bullet zip.
write("deflect", synth("square", 600, slide=30.0, duty=0.2, sustain=0.02, decay=0.1, volume=0.18))

# --- UI ---------------------------------------------------------------------
write("blip", synth("square", 720, duty=0.5, sustain=0.025, decay=0.03, volume=0.18))
write("select", mix(
    synth("square", 523, duty=0.5, sustain=0.05, decay=0.02, volume=0.2),
    offset(synth("square", 784, duty=0.5, sustain=0.05, decay=0.02, volume=0.2), 0.06),
    offset(synth("square", 1047, duty=0.5, sustain=0.06, decay=0.15, volume=0.2), 0.12)))
write("type", synth("square", 1600, duty=0.5, sustain=0.006, decay=0.012, volume=0.06))
write("wave", mix(
    synth("square", 392, duty=0.25, sustain=0.06, decay=0.02, volume=0.18),
    offset(synth("square", 523, duty=0.25, sustain=0.06, decay=0.02, volume=0.18), 0.08),
    offset(synth("square", 659, duty=0.25, sustain=0.1, decay=0.2, volume=0.18), 0.16)))

# --- Deflect / posture (Sekiro-style) -----------------------------------------
# Deflect clang: inharmonic metallic partials with a sharp attack + noise tick.
write("clang", mix(
    synth("square", 1320, duty=0.25, sustain=0.01, decay=0.22, punch=1.0, volume=0.22),
    synth("sine", 2093, sustain=0.005, decay=0.35, volume=0.25),
    synth("sine", 2960, sustain=0.005, decay=0.25, volume=0.18),
    synth("tri", 3720, sustain=0.003, decay=0.18, volume=0.12),
    synth("noise", 5000, sustain=0.005, decay=0.03, volume=0.35, seed=31)))
# Posture break: low gong swell.
write("posture_break", mix(
    synth("sine", 110, sustain=0.1, decay=0.9, punch=0.6, vib_depth=0.01, vib_speed=5, volume=0.45),
    synth("square", 220, duty=0.5, sustain=0.05, decay=0.5, lowpass=0.2, volume=0.2),
    synth("sine", 331, sustain=0.05, decay=0.7, volume=0.2),
    synth("noise", 800, sustain=0.02, decay=0.2, lowpass=0.5, volume=0.3, seed=32)))
# Deathblow: heavy slash + crunch + low boom.
write("deathblow", mix(
    synth("noise", 3000, slide=-10.0, sustain=0.04, decay=0.18, lowpass=0.6, volume=0.45, seed=33),
    offset(synth("square", 160, slide=-3.0, duty=0.5, sustain=0.08, decay=0.45, punch=1.0, volume=0.4), 0.05),
    offset(synth("noise", 300, slide=-2.0, sustain=0.05, decay=0.5, lowpass=0.4, volume=0.5, seed=34), 0.05)))
# Perilous warning: harsh descending double stab.
write("perilous", mix(
    synth("saw", 880, slide=-3.0, sustain=0.06, decay=0.05, volume=0.25),
    offset(synth("saw", 660, slide=-3.0, sustain=0.08, decay=0.1, volume=0.25), 0.1)))
