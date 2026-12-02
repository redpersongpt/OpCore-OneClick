step partition
for NODE in $(lsblk -lnpo NAME,TYPE "$DEV" | awk '$2 == "part" { print $1 }'); do
  wipefs -a "$NODE" >/dev/null 2>&1 || true
done
wipefs -a "$DEV" >/dev/null 2>&1 || fail WIPE_FAILED
case "$PARTTOOL" in
  sgdisk)
    sgdisk -Z "$DEV" >/dev/null 2>&1 || true
    sgdisk -o -n 1:0:0 -t 1:EF00 -c 1:"$LABEL" "$DEV" >/dev/null || fail PARTITION_FAILED ;;
  sfdisk)
    printf 'label: gpt\n,,U\n' | sfdisk --wipe always "$DEV" >/dev/null || fail PARTITION_FAILED ;;
  parted)
    parted -s "$DEV" mklabel gpt mkpart "$LABEL" fat32 1MiB 100% set 1 esp on >/dev/null || fail PARTITION_FAILED ;;
esac
blockdev --rereadpt "$DEV" 2>/dev/null || partprobe "$DEV" 2>/dev/null || partx -u "$DEV" 2>/dev/null || true
if command -v udevadm >/dev/null 2>&1; then udevadm settle --timeout=30 2>/dev/null || true; fi
PART=
i=0
while [ "$i" -lt 15 ]; do
  PART=$(lsblk -lnpo NAME,TYPE,PARTTYPE "$DEV" | awk '$2 == "part" && tolower($3) == "c12a7328-f81f-11d2-ba4b-00a0c93ec93b" { print $1; exit }')
  if [ -n "$PART" ] && [ -b "$PART" ]; then break; fi
  PART=
  i=$((i + 1))
  sleep 1
done
[ -n "$PART" ] || fail PARTITION_MISSING
release "$PART" || fail UNMOUNT_FAILED "$PART"

step format
"$MKFS" -F 32 -n "$LABEL" "$PART" >/dev/null || fail FORMAT_FAILED
release "$PART" || fail UNMOUNT_FAILED "$PART"
