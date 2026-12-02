import struct
import tempfile
import unittest
from pathlib import Path

from check_binary_stripped import MACHO_LOCAL_SYMBOL_LIMIT, main, problem


def pe(symbols: int) -> bytes:
    image = bytearray(0x40)
    struct.pack_into("<I", image, 0x3C, 0x40)
    return bytes(b"MZ" + image[2:]) + b"PE\0\0" + struct.pack("<HHIII", 0x8664, 3, 0, 0, symbols)


def macho(local_symbols: int) -> bytes:
    header = struct.pack("<8I", 0xFEEDFACF, 0x0100000C, 0, 2, 1, 80, 0, 0)
    dysymtab = struct.pack("<II", 0x0B, 80) + struct.pack("<I", 0) + struct.pack("<I", local_symbols)
    return header + dysymtab.ljust(80, b"\0")


def fat(*slices: bytes) -> bytes:
    table = struct.pack(">II", 0xCAFEBABE, len(slices))
    offset = 8 + 20 * len(slices)
    body = b""
    for image in slices:
        table += struct.pack(">5I", 0x0100000C, 0, offset + len(body), len(image), 14)
        body += image
    return table + body


def elf(with_symtab: bool) -> bytes:
    header = bytearray(64)
    header[:7] = b"\x7fELF\x02\x01\x01"
    struct.pack_into("<Q", header, 0x28, 64)
    struct.pack_into("<HH", header, 0x3A, 64, 2)
    sections = bytearray(128)
    struct.pack_into("<I", sections, 64 + 4, 2 if with_symtab else 1)
    return bytes(header + sections)


class BinaryStrippedTests(unittest.TestCase):
    def check(self, data: bytes) -> str | None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "binary"
            path.write_bytes(data)
            return problem(path)

    def test_macho_with_local_symbols_fails(self) -> None:
        self.assertIn("local symbols", self.check(macho(MACHO_LOCAL_SYMBOL_LIMIT + 1)))

    def test_stripped_macho_passes(self) -> None:
        self.assertIsNone(self.check(macho(3)))

    def test_every_slice_of_a_fat_macho_is_checked(self) -> None:
        self.assertIn("local symbols", self.check(fat(macho(3), macho(5000))))
        self.assertIsNone(self.check(fat(macho(3), macho(4))))

    def test_elf_with_symtab_fails(self) -> None:
        self.assertIn(".symtab", self.check(elf(True)))

    def test_stripped_elf_passes(self) -> None:
        self.assertIsNone(self.check(elf(False)))

    def test_pe_without_coff_symbols_passes(self) -> None:
        self.assertIsNone(self.check(pe(0)))

    def test_pe_listing_coff_symbols_fails(self) -> None:
        self.assertIn("COFF symbols", self.check(pe(1200)))

    def test_exit_status_reports_failure(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            good, bad = Path(directory) / "good", Path(directory) / "bad"
            good.write_bytes(macho(0))
            bad.write_bytes(macho(9000))
            self.assertEqual(main([str(good)]), 0)
            self.assertEqual(main([str(good), str(bad)]), 1)


if __name__ == "__main__":
    unittest.main()
