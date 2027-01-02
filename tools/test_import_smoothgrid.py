"""Check voxel run counts, signed chunk origins, materials and clipping."""
from pathlib import Path
import tempfile
import unittest

from import_smoothgrid import decode, emit, payload


def chunk_offset(x,y,z):
    return bytes(b for values in zip(*(v.to_bytes(4,'big',signed=True) for v in (x,y,z))) for b in values)


def fixture():
    data=bytearray([1,5])
    data.extend(chunk_offset(-1,0,1))
    data.extend([8, 2|64,127, 3|64,15, 1])
    # Remaining empty cells, split into runs of up to 256 cells.
    remain=32**3-4
    while remain>0:
        count=min(remain,256)
        data.extend([128,count-1] if count>1 else [0])
        remain-=count
    return bytes(data)


class LegacyTerrainTest(unittest.TestCase):
    def test_signed_offsets_and_materials(self):
        patches,liquid=decode(fixture(),.5)
        self.assertEqual(liquid,1)
        self.assertEqual(patches,{
            (-4,0,4,8): {(0,0,0):True},
            (-4,0,4,2): {(1,0,0):True},
        })
        self.assertIn('Enum.Material.Rock',' '.join(emit(patches)))

    def test_reject_truncated_chunk(self):
        with self.assertRaisesRegex(ValueError,'Truncated voxel run'):
            decode(fixture()[:-1],.5)

    def test_xml_embedded_payload(self):
        import base64
        with tempfile.TemporaryDirectory() as tmp:
            p=Path(tmp)/'set.rbxlx'
            data=base64.b64encode(fixture()).decode('ascii')
            p.write_text('<roblox><Item class="Terrain"><Properties>'
                         f'<BinaryString name="SmoothGrid">{data}</BinaryString>'
                         '</Properties></Item></roblox>')
            self.assertEqual(payload(p),fixture())


if __name__=='__main__':
    unittest.main()
