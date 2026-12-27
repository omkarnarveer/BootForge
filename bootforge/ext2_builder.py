"""Pure-Python minimal valid ext2 filesystem image builder for Linux live persistence.

Supports creating `casper-rw` / `writable` (Ubuntu/Mint/Pop!_OS) and `persistence` (Debian/Kali)
ext2 images natively on Windows without requiring WSL or external Linux tools.
"""

import math
import struct
import threading
import time
from pathlib import Path
from typing import Callable, Optional

EXT2_SUPER_MAGIC = 0xEF53
EXT2_BLOCK_SIZE = 4096
EXT2_INODE_SIZE = 128
EXT2_ROOT_INO = 2
EXT2_FIRST_INO = 11
EXT2_BLOCKS_PER_GROUP = 32768  # 128 MB per group with 4 KB blocks
EXT2_GOOD_OLD_REV = 0
EXT2_DYNAMIC_REV = 1

# File modes
S_IFDIR = 0x4000
S_IFREG = 0x8000

# Directory entry file types
EXT2_FT_REG_FILE = 1
EXT2_FT_DIR = 2


def _dir_entry(inode: int, name: bytes, file_type: int, rec_len: Optional[int] = None) -> bytes:
    name_len = len(name)
    min_len = ((8 + name_len) + 3) & ~3
    rlen = min_len if rec_len is None else rec_len
    return struct.pack("<IHBB", inode, rlen, name_len, file_type) + name + b"\x00" * (rlen - 8 - name_len)


def _make_inode(mode: int, size: int, links_count: int, blocks_512: int, direct_blocks, ts: int) -> bytes:
    buf = bytearray(EXT2_INODE_SIZE)
    struct.pack_into("<H", buf, 0, mode)
    struct.pack_into("<H", buf, 2, 0)              # i_uid
    struct.pack_into("<I", buf, 4, size)           # i_size
    struct.pack_into("<I", buf, 8, ts)             # i_atime
    struct.pack_into("<I", buf, 12, ts)            # i_ctime
    struct.pack_into("<I", buf, 16, ts)            # i_mtime
    struct.pack_into("<I", buf, 20, 0)             # i_dtime
    struct.pack_into("<H", buf, 24, 0)             # i_gid
    struct.pack_into("<H", buf, 26, links_count)   # i_links_count
    struct.pack_into("<I", buf, 28, blocks_512)    # i_blocks (512-byte units)
    struct.pack_into("<I", buf, 32, 0)             # i_flags
    struct.pack_into("<I", buf, 36, 0)             # i_osd1
    for i, blk in enumerate(direct_blocks[:12]):
        struct.pack_into("<I", buf, 40 + i * 4, blk)
    return bytes(buf)


def create_ext2_image(
    out_path: Path,
    size_mb: int,
    volume_label: str = "casper-rw",
    include_persistence_conf: bool = True,
    on_progress: Optional[Callable[[float, str], None]] = None,
    cancel_event: Optional[threading.Event] = None,
) -> dict:
    """Create a valid ext2 filesystem image of size_mb MB.

    If include_persistence_conf is True, writes `/persistence.conf` containing `/ union\\n`
    so Debian/Kali live persistence works out of the box (Ubuntu casper ignores it harmlessly).
    """
    if size_mb < 8:
        raise ValueError("Persistence image must be at least 8 MB.")
    bs = EXT2_BLOCK_SIZE
    total_bytes = int(size_mb) * 1024 * 1024
    total_blocks = total_bytes // bs
    blocks_per_group = EXT2_BLOCKS_PER_GROUP
    num_groups = math.ceil(total_blocks / blocks_per_group)
    # Inodes per group: modest sane density (multiple of 8 * (bs / 128) = 256)
    inodes_per_group = max(256, min(8192, (min(total_blocks, blocks_per_group) // 4 + 255) & ~255))
    inode_table_blocks = (inodes_per_group * EXT2_INODE_SIZE) // bs
    total_inodes = inodes_per_group * num_groups

    gdt_blocks = max(1, math.ceil((num_groups * 32) / bs))
    ts = int(time.time())
    uuid_bytes = b"BootForgeExt2001"
    label_bytes = volume_label.encode("ascii", errors="ignore")[:16].ljust(16, b"\x00")

    # Compute per-group metadata layout (block 0 is superblock for group 0 because bs=4096)
    group_meta = []
    free_blocks_total = 0
    for g in range(num_groups):
        g_start = g * blocks_per_group
        g_blocks = min(blocks_per_group, total_blocks - g_start)
        # Keep superblock + GDT in group 0 (classic safe ext2 layout, sparse_super-style)
        has_sb = (g == 0)
        offset = (1 + gdt_blocks) if has_sb else 0
        blk_bitmap = g_start + offset
        ino_bitmap = blk_bitmap + 1
        ino_table = ino_bitmap + 1
        meta_count = offset + 2 + inode_table_blocks
        # Group 0 also allocates: root dir block (1), lost+found block (1), optional persistence.conf block (1)
        extra_used = (3 if include_persistence_conf else 2) if g == 0 else 0
        used_in_group = meta_count + extra_used
        free_in_group = max(0, g_blocks - used_in_group)
        free_blocks_total += free_in_group
        group_meta.append({
            "g_start": g_start,
            "g_blocks": g_blocks,
            "blk_bitmap": blk_bitmap,
            "ino_bitmap": ino_bitmap,
            "ino_table": ino_table,
            "meta_count": meta_count,
            "extra_used": extra_used,
            "free_blocks": free_in_group,
            "first_data_blk": g_start + meta_count,
        })

    # Reserved inodes in group 0: 1..10 reserved, 11 = lost+found, 12 = persistence.conf (optional)
    used_inodes_g0 = 12 if include_persistence_conf else 11
    free_inodes_total = total_inodes - used_inodes_g0

    # Prepare group 0 special data block indices
    g0_data = group_meta[0]["first_data_blk"]
    root_dir_blk = g0_data
    lost_found_blk = g0_data + 1
    pconf_blk = g0_data + 2 if include_persistence_conf else 0

    out_path = Path(out_path)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    zero_chunk = b"\x00" * (4 * 1024 * 1024)

    # First allocate & zero-fill image file cleanly (with progress & cancel support)
    written = 0
    with open(out_path, "wb") as f:
        while written < total_bytes:
            if cancel_event and cancel_event.is_set():
                raise InterruptedError("ext2 persistence image creation cancelled.")
            chunk_len = min(len(zero_chunk), total_bytes - written)
            f.write(zero_chunk[:chunk_len])
            written += chunk_len
            if on_progress and total_bytes > 0:
                pct = min(90.0, 90.0 * written / total_bytes)
                on_progress(pct, f"Allocating ext2 persistence image ({written // (1024 * 1024)}/{size_mb} MB)...")

        # Write Superblock at byte offset 1024 (1024 bytes)
        sb = bytearray(1024)
        struct.pack_into("<I", sb, 0, total_inodes)          # s_inodes_count
        struct.pack_into("<I", sb, 4, total_blocks)          # s_blocks_count
        struct.pack_into("<I", sb, 8, 0)                     # s_r_blocks_count
        struct.pack_into("<I", sb, 12, free_blocks_total)    # s_free_blocks_count
        struct.pack_into("<I", sb, 16, free_inodes_total)    # s_free_inodes_count
        struct.pack_into("<I", sb, 20, 0)                    # s_first_data_block (0 for 4K blocks)
        struct.pack_into("<I", sb, 24, 2)                    # s_log_block_size (1024 << 2 = 4096)
        struct.pack_into("<I", sb, 28, 2)                    # s_log_frag_size
        struct.pack_into("<I", sb, 32, blocks_per_group)     # s_blocks_per_group
        struct.pack_into("<I", sb, 36, blocks_per_group)     # s_frags_per_group
        struct.pack_into("<I", sb, 40, inodes_per_group)     # s_inodes_per_group
        struct.pack_into("<I", sb, 44, ts)                   # s_mtime
        struct.pack_into("<I", sb, 48, ts)                   # s_wtime
        struct.pack_into("<H", sb, 52, 0)                    # s_mnt_count
        struct.pack_into("<H", sb, 54, 65535)                # s_max_mnt_count
        struct.pack_into("<H", sb, 56, EXT2_SUPER_MAGIC)     # s_magic
        struct.pack_into("<H", sb, 58, 1)                    # s_state (clean)
        struct.pack_into("<H", sb, 60, 1)                    # s_errors (continue)
        struct.pack_into("<H", sb, 62, 0)                    # s_minor_rev_level
        struct.pack_into("<I", sb, 64, ts)                   # s_lastcheck
        struct.pack_into("<I", sb, 68, 0)                    # s_checkinterval
        struct.pack_into("<I", sb, 72, 0)                    # s_creator_os (Linux)
        struct.pack_into("<I", sb, 76, EXT2_DYNAMIC_REV)     # s_rev_level
        struct.pack_into("<H", sb, 80, 0)                    # s_def_resuid
        struct.pack_into("<H", sb, 82, 0)                    # s_def_resgid
        struct.pack_into("<I", sb, 84, EXT2_FIRST_INO)       # s_first_ino
        struct.pack_into("<H", sb, 88, EXT2_INODE_SIZE)      # s_inode_size
        struct.pack_into("<H", sb, 90, 0)                    # s_block_group_nr
        struct.pack_into("<I", sb, 92, 0)                    # s_feature_compat
        struct.pack_into("<I", sb, 96, 0x0002)               # s_feature_incompat (FILETYPE)
        struct.pack_into("<I", sb, 100, 0x0001)              # s_feature_ro_compat (SPARSE_SUPER)
        sb[104:120] = uuid_bytes
        sb[120:136] = label_bytes
        f.seek(1024)
        f.write(sb)

        # Write Group Descriptor Table at block 1
        gdt = bytearray(gdt_blocks * bs)
        for g, m in enumerate(group_meta):
            free_inodes_g = (inodes_per_group - used_inodes_g0) if g == 0 else inodes_per_group
            used_dirs_g = 2 if g == 0 else 0  # '/' and '/lost+found'
            struct.pack_into(
                "<IIIHHH",
                gdt,
                g * 32,
                m["blk_bitmap"],
                m["ino_bitmap"],
                m["ino_table"],
                m["free_blocks"],
                free_inodes_g,
                used_dirs_g,
            )
        f.seek(bs * 1)
        f.write(gdt)

        # Write block & inode bitmaps for each group
        for g, m in enumerate(group_meta):
            bbm = bytearray(bs)
            used_local = m["meta_count"] + m["extra_used"]
            for i in range(used_local):
                bbm[i >> 3] |= (1 << (i & 7))
            # Mark tail bits beyond group size as used
            for i in range(m["g_blocks"], bs * 8):
                bbm[i >> 3] |= (1 << (i & 7))
            f.seek(m["blk_bitmap"] * bs)
            f.write(bbm)

            ibm = bytearray(bs)
            if g == 0:
                for i in range(used_inodes_g0):
                    ibm[i >> 3] |= (1 << (i & 7))
            for i in range(inodes_per_group, bs * 8):
                ibm[i >> 3] |= (1 << (i & 7))
            f.seek(m["ino_bitmap"] * bs)
            f.write(ibm)

        # Write group 0 inodes (2 = root, 11 = lost+found, 12 = persistence.conf)
        ino_base = group_meta[0]["ino_table"] * bs
        root_inode = _make_inode(S_IFDIR | 0o755, bs, 3, bs // 512, [root_dir_blk], ts)
        f.seek(ino_base + (EXT2_ROOT_INO - 1) * EXT2_INODE_SIZE)
        f.write(root_inode)

        lf_inode = _make_inode(S_IFDIR | 0o700, bs, 2, bs // 512, [lost_found_blk], ts)
        f.seek(ino_base + (11 - 1) * EXT2_INODE_SIZE)
        f.write(lf_inode)

        pconf_data = b"/ union\n"
        if include_persistence_conf:
            pc_inode = _make_inode(S_IFREG | 0o644, len(pconf_data), 1, bs // 512, [pconf_blk], ts)
            f.seek(ino_base + (12 - 1) * EXT2_INODE_SIZE)
            f.write(pc_inode)

        # Write root directory block
        e_dot = _dir_entry(EXT2_ROOT_INO, b".", EXT2_FT_DIR)
        e_dotdot = _dir_entry(EXT2_ROOT_INO, b"..", EXT2_FT_DIR)
        if include_persistence_conf:
            e_lf = _dir_entry(11, b"lost+found", EXT2_FT_DIR)
            rem = bs - (len(e_dot) + len(e_dotdot) + len(e_lf))
            e_pc = _dir_entry(12, b"persistence.conf", EXT2_FT_REG_FILE, rec_len=rem)
            root_block = e_dot + e_dotdot + e_lf + e_pc
        else:
            rem = bs - (len(e_dot) + len(e_dotdot))
            e_lf = _dir_entry(11, b"lost+found", EXT2_FT_DIR, rec_len=rem)
            root_block = e_dot + e_dotdot + e_lf
        f.seek(root_dir_blk * bs)
        f.write(root_block)

        # Write lost+found directory block
        lf_dot = _dir_entry(11, b".", EXT2_FT_DIR)
        lf_dotdot = _dir_entry(EXT2_ROOT_INO, b"..", EXT2_FT_DIR, rec_len=bs - len(lf_dot))
        f.seek(lost_found_blk * bs)
        f.write(lf_dot + lf_dotdot)

        # Write persistence.conf content
        if include_persistence_conf:
            blk = bytearray(bs)
            blk[: len(pconf_data)] = pconf_data
            f.seek(pconf_blk * bs)
            f.write(blk)

        f.flush()

    if on_progress:
        on_progress(100.0, f"ext2 persistence image ready ({size_mb} MB, label '{volume_label}').")

    return {
        "path": str(out_path),
        "size_mb": size_mb,
        "bytes": total_bytes,
        "label": volume_label,
        "groups": num_groups,
        "free_blocks": free_blocks_total,
        "has_persistence_conf": include_persistence_conf,
    }
