# Called by the Linux host smoke test in its private temporary directory.
set -eu
export LC_ALL=C
umask 077
BASE=$1
PARTTOOL=$2
PARTITION_SCRIPT=$3
IMAGE=$BASE/$PARTTOOL.img
MNT=$BASE/mount
DEV=
MOUNTED=
LABEL=OPENCORE
MKFS=mkfs.fat
step() { printf 'STEP %s\n' "$1"; }
fail() { printf 'FAIL %s\n' "$*" >&2; exit 3; }
release() { ! findmnt -rn -S "$1" >/dev/null; }
cleanup() {
  if [ -n "$MOUNTED" ]; then umount "$MNT" || return; fi
  if [ -n "$DEV" ]; then losetup -d "$DEV"; fi
}
trap cleanup EXIT
[ ! -e "$IMAGE" ]
size=${4:-150994944}
truncate -s "$size" "$IMAGE"
chown --reference="$BASE" "$IMAGE"
DEV=$(losetup --find --show --partscan "$IMAGE")
[ "$(losetup -j "$IMAGE" | cut -d: -f1)" = "$DEV" ]
[ "$(lsblk -dnro TYPE "$DEV")" = loop ]
[ "$(blockdev --getsize64 "$DEV")" = "$size" ]
printf 'label: dos\n,40M,L\n,,L\n' | sfdisk --quiet "$DEV"
udevadm settle
. "$PARTITION_SCRIPT"
[ "$(lsblk -dnro PTTYPE "$DEV")" = gpt ]
[ "$(lsblk -lno TYPE "$DEV" | grep -cx part)" = 1 ]
[ "$(blkid -p -s TYPE -o value "$PART")" = vfat ]
[ "$(blkid -p -s LABEL -o value "$PART")" = OPENCORE ]
mount -t vfat -o nodev,nosuid,noexec "$PART" "$MNT"
MOUNTED=1
. "$BASE/copy.sh"
sync
umount "$MNT"
MOUNTED=
blockdev --flushbufs "$PART"
mount -t vfat -o ro,nodev,nosuid,noexec "$PART" "$MNT"
MOUNTED=1
[ ! -e "$MNT/EFI/OC/._config.plist" ]
. "$BASE/read.sh"
# Keep the verified image intact when it is going straight to the firmware test.
[ "$#" -lt 4 ] || exit 0
mount -o remount,rw "$MNT"
printf IMAGE > "$MNT/com.apple.recovery.boot/BaseSystem.dmg"
umount "$MNT"
MOUNTED=
blockdev --flushbufs "$PART"
mount -t vfat -o ro,nodev,nosuid,noexec "$PART" "$MNT"
MOUNTED=1
echo DAMAGED
. "$BASE/read.sh"
