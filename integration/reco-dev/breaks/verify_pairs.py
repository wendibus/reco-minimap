"""Audit indexed MJPEG pairs without reading the whole game into RAM."""
import json,sys
from pathlib import Path

def verify(folder):
    offsets=[0,0]
    count=0
    prev=-1
    gaps=0
    skew=None
    with (folder/'left.mjpg').open('rb') as a,(folder/'right.mjpg').open('rb') as b,(folder/'pairs.jsonl').open() as idx:
        for line in idx:
            entry=json.loads(line)
            if entry['offset']!=offsets or entry['seq']<=prev:raise ValueError(f'index mismatch at {count}')
            if prev>=0:gaps+=entry['seq']-prev-1
            prev=entry['seq']
            times=entry['capture_us']
            if len(times)==2:skew=max(skew or 0,abs(times[1]-times[0]))
            for side,f in enumerate((a,b)):
                n=entry['bytes'][side]
                if n<4 or f.read(2)!=b'\xff\xd8':raise ValueError(f'missing JPEG at {count}')
                f.seek(n-4,1)
                if f.read(2)!=b'\xff\xd9':raise ValueError(f'incomplete JPEG at {count}')
                offsets[side]+=n
            count+=1
        if not count or a.read(1) or b.read(1):raise ValueError('empty index or uncommitted bytes')
    return dict(pairs=count,bytes=offsets,skipped_including_pauses=gaps,max_skew_us=skew)

if __name__=='__main__':print(json.dumps(verify(Path(sys.argv[1]))))
