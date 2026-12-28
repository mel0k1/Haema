import struct, sys

SECT = 512
RESERVED = 32
FATSZ = 100
CLU_SEC = 4
DISK_SECTORS = 16384
DATA_LBA = RESERVED + 2 * FATSZ
MOTD = b"Haema 0.5: vfsd serves files from fat32\n"


def cluster_lba(c):
    return DATA_LBA + (c - 2) * CLU_SEC


def dir_entry(name, cluster, size, attr):
    base = name.ljust(8)[:8].upper().encode()
    ext = b"   "
    e = bytearray(32)
    e[0:8] = base
    e[8:11] = ext
    e[11] = attr
    e[26:28] = struct.pack("<H", cluster & 0xFFFF)
    e[20:22] = struct.pack("<H", (cluster >> 16) & 0xFFFF)
    e[28:32] = struct.pack("<I", size)
    return bytes(e)


def main(out, motd_path=None):
    motd = MOTD if motd_path is None else open(motd_path, "rb").read()
    img = bytearray(DISK_SECTORS * SECT)
    bpb = bytearray(SECT)
    bpb[0:3] = b"\xeb\x3c\x90"
    bpb[3:11] = b"HAEMAFAT"
    struct.pack_into("<H", bpb, 11, SECT)
    bpb[13] = CLU_SEC
    struct.pack_into("<H", bpb, 14, RESERVED)
    bpb[16] = 2
    struct.pack_into("<H", bpb, 17, 0)
    bpb[21] = 0xF8
    struct.pack_into("<H", bpb, 24, 63)
    struct.pack_into("<H", bpb, 26, 16)
    struct.pack_into("<I", bpb, 28, 0)
    struct.pack_into("<I", bpb, 32, DISK_SECTORS)
    struct.pack_into("<I", bpb, 36, FATSZ)
    struct.pack_into("<H", bpb, 40, 0)
    struct.pack_into("<H", bpb, 42, 0)
    struct.pack_into("<I", bpb, 44, 2)
    struct.pack_into("<H", bpb, 48, 1)
    struct.pack_into("<H", bpb, 50, 6)
    bpb[82:90] = b"FAT32   "
    struct.pack_into("<H", bpb, 510, 0xAA55)
    img[0:SECT] = bpb

    fsinfo = bytearray(SECT)
    struct.pack_into("<I", fsinfo, 0, 0x41615252)
    struct.pack_into("<I", fsinfo, 484, 0x61417272)
    struct.pack_into("<I", fsinfo, 488, 4037)
    struct.pack_into("<I", fsinfo, 492, 6)
    struct.pack_into("<H", fsinfo, 510, 0xAA55)
    img[1 * SECT:2 * SECT] = fsinfo

    fat = bytearray(FATSZ * SECT)
    struct.pack_into("<I", fat, 0, 0x0FFFFFF8)
    struct.pack_into("<I", fat, 4, 0x0FFFFFFF)
    for c in (2, 3, 4):
        struct.pack_into("<I", fat, c * 4, 0x0FFFFFFF)
    fat_end = RESERVED + FATSZ
    img[RESERVED * SECT:fat_end * SECT] = fat
    img[fat_end * SECT:(fat_end + FATSZ) * SECT] = fat

    root = bytearray(CLU_SEC * SECT)
    root[0:32] = dir_entry("ETC", 3, 0, 0x10)
    img[cluster_lba(2) * SECT:(cluster_lba(2) + CLU_SEC) * SECT] = root

    etc = bytearray(CLU_SEC * SECT)
    etc[0:32] = dir_entry("MOTD", 4, len(motd), 0x20)
    img[cluster_lba(3) * SECT:(cluster_lba(3) + CLU_SEC) * SECT] = etc

    data = bytearray(CLU_SEC * SECT)
    data[0:len(motd)] = motd
    img[cluster_lba(4) * SECT:(cluster_lba(4) + CLU_SEC) * SECT] = data

    open(out, "wb").write(bytes(img))
    print("fat image:", out, len(motd), "bytes motd")


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2] if len(sys.argv) > 2 else None)
