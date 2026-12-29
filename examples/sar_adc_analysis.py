"""DNL, INL and the effective number of bits, from the file that tb_sar_adc_10b.vams writes.

Run it in the folder of the file: python3 sar_adc_analysis.py [file] [bits]
It needs NumPy.
"""

import csv
import sys

import numpy as np


def read_codes(path):
    """Return the codes of the ramp and those of the sine."""
    codes = {"RAMP": [], "SINE": []}
    with open(path, newline="") as file:
        for row in csv.DictReader(file):
            codes[row["phase"]].append(int(row["dout"]))
    return np.array(codes["RAMP"], dtype=int), np.array(codes["SINE"], dtype=int)


def linearity(ramp, bits):
    """Return DNL and INL in LSB for all codes but the first and the last.

    A code that is hit more often than the average is wider. The two at the ends also collect
    everything outside of the range, so their hits say nothing about their width.
    """
    hits = np.bincount(ramp, minlength=2**bits)[1:-1]
    dnl = hits / hits.mean() - 1
    return dnl, np.cumsum(dnl)


def signal_to_noise_and_distortion(sine):
    """Return the ratio in dB for a record of whole cycles.

    Such a record needs no window: the sine is in one bin, and all others are errors.
    """
    power = np.abs(np.fft.rfft(sine - sine.mean())) ** 2
    # For an even number of samples the last bin stands alone; the others have a twin.
    power[1:-1 if len(sine) % 2 == 0 else None] *= 2
    signal = power.max()
    return 10 * np.log10(signal / (power.sum() - signal))


def main(path="sar_adc_results.csv", bits="10"):
    ramp, sine = read_codes(path)
    if len(ramp) >= 8 * 2 ** int(bits):
        dnl, inl = linearity(ramp, int(bits))
        print(f"DNL {dnl.min():.2f} to {dnl.max():.2f} LSB, INL {inl.min():.2f} to {inl.max():.2f} LSB")
    else:
        print(f"DNL and INL need 8 samples of the ramp for each code: N_RAMP={8 * 2 ** int(bits)}")
    if len(sine) == 0:
        print("SNDR and the effective number of bits need a sine")
        return
    ratio = signal_to_noise_and_distortion(sine)
    print(f"SNDR {ratio:.2f} dB, effective number of bits {(ratio - 1.76) / 6.02:.2f}")


if __name__ == "__main__":
    main(*sys.argv[1:])
