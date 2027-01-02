"""Convert a local legacy Roblox SmoothGrid payload to an editable voxel scene.

Based on the published layout at
https://github.com/checkraisefold/rbx-dom/blob/terrain/docs/smooth-grid.md .
The fixture-compatible signed chunk offsets use interleaved big-endian i32s.
"""
import argparse
import base64
from collections import defaultdict
from pathlib import Path
import sys
from xml.etree import ElementTree

MATERIALS=('Air','Water','Grass','Slate','Concrete','Brick','Sand','WoodPlanks',
           'Rock','Glacier','Snow','Sandstone','Mud','Basalt','Ground','CrackedLava',
           'Asphalt','Cobblestone','Ice','LeafyGrass','Salt','Limestone','Pavement')
SIDE=32
PATCH=8


def payload(path):
    if path.stat().st_size>64*1024*1024:
        raise ValueError('Input exceeds the 64 MiB conversion limit')
    raw=path.read_bytes()
    if path.suffix.lower()!='.rbxlx':
        return raw
    terrains=ElementTree.fromstring(raw).findall(".//Item[@class='Terrain']")
    if len(terrains)!=1:
        raise ValueError('Expected exactly one Terrain item in .rbxlx')
    item=terrains[0]
    if item.find("./Properties/AssetContentMap[@name='VoxelGridAssetContentMap']") is not None:
        expanded=item.find("./Properties/AssetContentMap[@name='VoxelGridAssetContentMap']")
        if len(expanded):
            raise ValueError('Expanded Terrain asset maps are not legacy SmoothGrid')
    blob=item.findtext("./Properties/BinaryString[@name='SmoothGrid']")
    return base64.b64decode(''.join((blob or '').split()),validate=True)


def decode(data, threshold):
    if data[:2]!=bytes((1,5)):
        raise ValueError('Expected legacy SmoothGrid version 1 and 32-voxel chunks')
    src=memoryview(data)
    at=2
    pos=(0,0,0)
    seen=set()
    patches=defaultdict(dict)
    liquid=0
    def take():
        nonlocal at
        if at>=len(src):
            raise ValueError('Truncated voxel run')
        b=src[at]
        at+=1
        return b
    while at<len(src):
        chunk=src[at:at+12]
        if len(chunk)!=12:
            raise ValueError('Truncated terrain chunk offset')
        at+=12
        delta=tuple(int.from_bytes(bytes(chunk[i::3]),'big',signed=True) for i in range(3))
        pos=tuple(x+d for x,d in zip(pos,delta))
        if pos in seen or len(seen)>=256 or any(abs(x)>=65536 for x in pos):
            raise ValueError('Duplicate chunk or terrain outside the conversion budget')
        seen.add(pos)
        i=0
        while i<SIDE**3:
            flag=take()
            material=flag & 63
            if material>=len(MATERIALS):
                raise ValueError(f'Unsupported terrain material index {material}')
            occupancy=(take()+1)/256 if flag&64 else 1
            count=take() if flag&128 else 0
            if flag&128 and count==0:
                liquid+=bool(take())
            stop=i+count+1
            if stop>SIDE**3:
                raise ValueError('Voxel run crosses chunk boundary')
            if material==1:
                liquid+=count+1
            if material>1 and occupancy>=threshold:
                for index in range(i,stop):
                    x=pos[0]*SIDE+index%SIDE
                    y=pos[1]*SIDE+index//(SIDE*SIDE)
                    z=pos[2]*SIDE+index//SIDE%SIDE
                    patch=(x//PATCH,y//PATCH,z//PATCH,material)
                    patches[patch][x%PATCH,y%PATCH,z%PATCH]=True
                if len(patches)>4096:
                    raise ValueError('Too many visible material patches')
            i=stop
    return patches,liquid


def emit(patches):
    yield '-- Legacy SmoothGrid converted to 4-stud solid voxels.'
    yield 'return function(parent)'
    yield '    local V=Vector3.new'
    for (px,py,pz,m), cells in sorted(patches.items()):
        yield '    do'
        yield f'        local patch=TerrainChunks.new(parent,V({px*32},{py*32},{pz*32}),4,V(8,8,8),Enum.Material.{MATERIALS[m]})'
        for y in range(PATCH):
            for z in range(PATCH):
                x=0
                while x<PATCH:
                    if (x,y,z) not in cells:
                        x+=1
                        continue
                    end=x+1
                    while (end,y,z) in cells:
                        end+=1
                    yield f'        patch.fill(V({x},{y},{z}),V({end},{y+1},{z+1}),true)'
                    x=end
        yield '        patch.rebuild()'
        yield '    end'
    yield 'end'


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('source',type=Path)
    parser.add_argument('output',type=Path)
    parser.add_argument('--occupancy',type=float,default=.5)
    args=parser.parse_args()
    if not 0<args.occupancy<=1:
        parser.error('Occupancy threshold must be in (0,1]')
    patches,liquid=decode(payload(args.source),args.occupancy)
    if not patches:
        parser.error('No solid terrain at the selected occupancy threshold')
    with args.output.open('x',encoding='utf8') as output:
        for line in emit(patches):
            output.write(line+'\n')
    print(f'Exported {sum(map(len,patches.values()))} voxels in {len(patches)} patches')
    if liquid:
        print(f'Ignored {liquid} occupied water cells',file=sys.stderr)


if __name__=='__main__':
    main()
