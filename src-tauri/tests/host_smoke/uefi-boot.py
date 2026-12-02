"""Boot a built EFI from a GPT/FAT32 USB image and inspect the firmware console."""

import json
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path


def command(stream, name, **arguments):
    request = {"execute": name, "arguments": arguments}
    stream.write(json.dumps(request).encode() + b"\n")
    stream.flush()
    while line := stream.readline():
        reply = json.loads(line)
        if "error" in reply:
            raise RuntimeError(f"{name}: {reply['error']}")
        if "return" in reply:
            return
    raise RuntimeError("QEMU closed the monitor")


def await_screen(stream, evidence, name, predicate):
    picture = evidence / f"{name}.ppm"
    deadline = time.monotonic() + 90
    last = ""
    while time.monotonic() < deadline:
        command(stream, "screendump", filename=str(picture))
        text = subprocess.check_output(
            ["tesseract", str(picture), "stdout", "--psm", "6"],
            text=True, stderr=subprocess.DEVNULL, timeout=15,
        )
        if text != last:
            (evidence / f"{name}.txt").write_text(text, encoding="utf-8")
            last = text
        match = predicate(text)
        if match:
            return match
        time.sleep(2)
    raise RuntimeError(f"Could not find {name} on the firmware console:\n{last}")


def shell_entry(text):
    if "opencorebootmenu" not in re.sub(r"[^a-z]", "", text.lower()):
        return None
    for line in text.splitlines():
        if "shell" in line.lower():
            match = re.search(r"\b([1-9])\s*[).:]", line)
            if match:
                return match.group(1)
    return None


def efi_image(root, scratch):
    manifest = json.loads((root / "kvm-picker-result.json").read_text(encoding="utf-8"))
    efi = Path(manifest["efiPath"]) / "EFI"
    image = scratch / "installer.img"
    fat = scratch / "volume.fat"
    with image.open("xb") as disk:
        disk.truncate(260 * 1024**2)
    subprocess.run(["sgdisk", "-n", "1:2048:+256M", "-t", "1:ef00", str(image)], check=True)
    subprocess.run(["mkfs.fat", "-C", "-F", "32", "-n", "OPENCORE", str(fat), "262144"], check=True)
    subprocess.run(["mcopy", "-i", str(fat), "-s", str(efi), "::/"], check=True)
    with image.open("r+b") as disk, fat.open("rb") as volume:
        disk.seek(1024**2)
        shutil.copyfileobj(volume, disk, length=1024**2)
    return image


def boot(root, scratch, recovery):
    evidence = root / "uefi"
    evidence.mkdir(exist_ok=True)
    image = root / "recovery-installer.img" if recovery else efi_image(root, scratch)
    firmware = Path("/usr/share/OVMF")
    shutil.copyfile(firmware / "OVMF_VARS_4M.fd", scratch / "vars.fd")
    args = [
        "qemu-system-x86_64", "-machine", "q35,accel=tcg", "-cpu", "max",
        "-m", "768", "-smp", "2", "-nic", "none", "-display", "none", "-no-reboot",
        "-drive", f"if=pflash,format=raw,readonly=on,file={firmware / 'OVMF_CODE_4M.fd'}",
        "-drive", "if=pflash,format=raw,file=vars.fd",
        "-drive", f"if=none,format=raw,id=installer,snapshot=on,file={image}",
        "-device", "qemu-xhci", "-device", "usb-storage,drive=installer,bootindex=1",
        "-qmp", "unix:monitor.sock,server=on,wait=off", "-serial", f"file:{evidence / 'serial.txt'}",
    ]
    with subprocess.Popen(args, cwd=scratch) as guest:
        try:
            monitor = scratch / "monitor.sock"
            for _ in range(100):
                if guest.poll() is not None:
                    raise RuntimeError(f"QEMU exited with status {guest.returncode}")
                if monitor.exists():
                    break
                time.sleep(0.1)
            with socket.socket(socket.AF_UNIX) as sock:
                sock.settimeout(20)
                sock.connect(str(monitor))
                with sock.makefile("rwb") as stream:
                    if "QMP" not in json.loads(stream.readline()):
                        raise RuntimeError("Missing QEMU monitor greeting")
                    command(stream, "qmp_capabilities")
                    entry = await_screen(stream, evidence, "picker", shell_entry)
                    if recovery:
                        # At VGA resolution Tesseract reads the VGA font's "m" as "i" on some runs.
                        entry_pattern = re.compile(
                            r"\b[1-9]\s*[).:]\s+(?:macOS (?:Base System|Recovery)|OPENCORE\s+\(external\)\s+\(d[mi]g\))",
                            re.IGNORECASE,
                        )
                        await_screen(stream, evidence, "recovery-picker", entry_pattern.search)
                        print("OpenCore discovered Apple Recovery on the written USB image")
                    command(stream, "send-key", keys=[{"type": "qcode", "data": entry}])
                    await_screen(stream, evidence, "shell", lambda text: "mapping table" in text.lower()
                                 or re.search(r"shell\s*>", text, re.IGNORECASE))
                    print("Booted the GPT installer and launched OpenShell from the OpenCore picker")
        finally:
            guest.terminate()
            try:
                guest.wait(timeout=8)
            except subprocess.TimeoutExpired:
                guest.kill()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="oneclick-uefi-") as temporary:
        boot(Path(sys.argv[1]).resolve(), Path(temporary), "--recovery" in sys.argv[2:])
