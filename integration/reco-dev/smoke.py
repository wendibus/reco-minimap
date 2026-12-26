"""Protocol test or live binary smoke test. No footage, model or cameras required."""
import json, socket, sys, tempfile, time, subprocess
from pathlib import Path

def packet(i):
    rows = [[0,1,.95,.25,.5,.08,.2,True,1080],
            [1,1,.91,.25,.5,.08,.2,True,1080],
            [1,0,.98,.6,.4,.02,.02,False,1080]]
    return (json.dumps(dict(v=1,t=i/8,flags=3,d=rows)).encode()+b'\n'
            + bytes(320*96+96*32) + bytes([255,0,0])*40*80*2)

def test_socket():
    a,b=socket.socketpair(socket.AF_UNIX,socket.SOCK_DGRAM)
    with a,b:
        a.setblocking(False)
        data = packet(1)
        a.send(data)
        assert b.recv(200000)==data
        for _ in range(1000):
            try: a.send(data)
            except BlockingIOError: return
        raise AssertionError('socket did not fill')

def test_receiver(binary):
    with tempfile.TemporaryDirectory() as d:
        path=Path(d)
        court=path/'test.json'
        court.write_text(json.dumps(dict(pano_w=1920,pano_h=1080,points=[
            dict(pano=[x,y],court=[28*x,15*y]) for x,y in [(0,0),(1,0),(1,1),(0,1)]])))
        addr=str(path/'data.sock')
        log=path/'frames.jsonl'
        proc=subprocess.Popen([binary,'live',addr,'--reco-feed','--court',str(court),
            '--court-right',str(court),'--home','ff0000','--away','0000ff',
            '--port','18765','--json',str(log)])
        try:
            for _ in range(100):
                if Path(addr).exists(): break
                assert proc.poll() is None
                time.sleep(.05)
            with socket.socket(socket.AF_UNIX,socket.SOCK_DGRAM) as sock:
                sock.settimeout(1)
                sock.sendto(packet(0)[:-1],addr)
                for i in range(1,13):
                    sock.sendto(packet(i),addr)
                    time.sleep(.14)
            frames=[json.loads(line) for line in log.read_text().splitlines()]
            assert len(frames)>=3
            for f in frames:
                p=f['performance']
                assert p['reco_feed'] and p['workers']==0 and p['crop_flags']==3
                assert p['detected_players']==1 and p['detected_balls']==1
                assert f['t']>0
        finally:
            proc.terminate()
            proc.wait(timeout=5)

if __name__=='__main__':
    test_socket()
    print('Local datagram and overload test passed')
    if len(sys.argv)>1:
        test_receiver(sys.argv[1])
        print('Live receiver test passed')
