import struct, sys

SECT = 512
RESERVED = 32
FATSZ = 31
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


def parse_bpb(img, fs_lba):
    off = fs_lba * SECT
    bpb = img[off:off + SECT]
    if bpb[82:90] != b"FAT32   ":
        raise SystemExit("mkfat: no fat32 signature at lba %d" % fs_lba)
    clu_sec = bpb[13]
    reserved, = struct.unpack_from("<H", bpb, 14)
    fatsz, = struct.unpack_from("<I", bpb, 36)
    root, = struct.unpack_from("<I", bpb, 44)
    if not clu_sec or not fatsz or root < 2:
        raise SystemExit("mkfat: bad bpb at lba %d" % fs_lba)
    return clu_sec, reserved, fatsz, root


def read_linear(img, hdr_lba, magic):
    off = hdr_lba * SECT
    hdr = img[off:off + SECT]
    if hdr[0:8] != struct.pack("<Q", magic):
        raise SystemExit("mkfat: bad linear magic at lba %d" % hdr_lba)
    size, = struct.unpack_from("<Q", hdr, 8)
    data = img[off + SECT: off + SECT + size]
    if len(data) != size:
        raise SystemExit("mkfat: short linear read at lba %d" % hdr_lba)
    return data


def read_path(img, fs_lba, path):
    clu_sec, reserved, fatsz, root = parse_bpb(img, fs_lba)
    fat_off = (fs_lba + reserved) * SECT
    data_lba = fs_lba + reserved + 2 * fatsz
    clu_bytes = clu_sec * SECT

    def nxt(c):
        e, = struct.unpack_from("<I", img, fat_off + c * 4)
        return e

    def clu(c):
        o = (data_lba + (c - 2) * clu_sec) * SECT
        return img[o:o + clu_bytes]

    def name11(comp):
        nm = bytearray(b" " * 11)
        b = comp.upper().encode()[:8]
        nm[:len(b)] = b
        return bytes(nm)

    def lookup(dir_clu, nm):
        c = dir_clu
        while 2 <= c < 0x0ffffff8:
            data = clu(c)
            for e in range(0, len(data), 32):
                b0 = data[e]
                if b0 == 0:
                    return None
                if b0 == 0xe5 or data[e + 11] & 0x08:
                    continue
                if data[e:e + 11] == nm:
                    lo, = struct.unpack_from("<H", data, e + 26)
                    hi, = struct.unpack_from("<H", data, e + 20)
                    size, = struct.unpack_from("<I", data, e + 28)
                    return (lo | (hi << 16), size)
            c = nxt(c)
        return None

    if path == "/KLOGJSON":
        return read_linear(img, 16494, 0x484d_4c4a_3130_3031)
    if path == "/JRNLSNAP":
        return read_linear(img, 17494, 0x484d_4c53_3130_3031)
    comps = [c for c in path.split("/") if c]
    if not comps:
        raise SystemExit("mkfat: bad path: %s" % path)
    cur = root
    for i, comp in enumerate(comps):
        found = lookup(cur, name11(comp))
        if found is None:
            raise SystemExit("mkfat: not found: %s" % path)
        c, size = found
        if i + 1 == len(comps):
            out = b""
            while 2 <= c < 0x0ffffff8 and len(out) < size:
                out += clu(c)[:size - len(out)]
                c = nxt(c)
            if len(out) != size:
                raise SystemExit("mkfat: short read: %s" % path)
            return out
        cur = c


if __name__ == "__main__":
    if len(sys.argv) >= 2 and sys.argv[1] == "--read":
        img = open(sys.argv[2], "rb").read()
        sys.stdout.buffer.write(read_path(img, int(sys.argv[3]), sys.argv[4]))
    else:
        main(sys.argv[1], sys.argv[2] if len(sys.argv) > 2 else None)
