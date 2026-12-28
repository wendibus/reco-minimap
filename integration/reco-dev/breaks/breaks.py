"""SharksTV break controller. Input: live JSONL, output: atomic local FHD I420 card."""
import argparse, json, os, time
from pathlib import Path
from collections import deque

def valid(n, hi=9999):
    return type(n) is int and 0 <= n <= hi

class Breaks:
    def __init__(self):
        self.prev = -1
        self.game = deque()
        self.shot = deque()
        self.stopped = None
        self.mode = None
        self.end = None
        self.period = None
        self.total = None
        self.last_score = None
        self.splits = {}
        self.source = None
        self.last = None
        self.lock = -1

    def stop(self,t):
        self.mode = self.last = self.source = None
        self.stopped=None
        self.lock = t+3
        self.shot.clear()
        self.game.clear()

    def update(self, f):
        t = float(f['t'])
        if t < self.prev:
            self.__init__()
        if self.prev >= 0 and t-self.prev > 2:
            self.stop(t)
        self.prev = t
        s = f.get('scoreboard') or {}
        p = s.get('period')
        if valid(p,12) and p:
            self.period = p
        a,b = s.get('home'),s.get('away')
        if valid(a,300) and valid(b,300):
            if (a,b)==self.last_score:
                self.total = a,b
            self.last_score = a,b
        clock = s.get('clock')
        if valid(clock,1800):
            if clock==0 and self.game and self.game[-1][1]==0 and not self.mode:
                if not self.end or t-self.end[0]>35:
                    self.end = t,self.period
            self.game.append((t,clock))
        sh = f.get('shot_clock') or {}
        v,ts = sh.get('value'),sh.get('t')
        if valid(v,60) and isinstance(ts,(int,float)) and 0<=t-ts<=1.6:
            if not self.shot or ts>self.shot[-1][0]:
                self.shot.append((ts,v))
        for q in (self.game,self.shot):
            while q and t-q[0][0]>6: q.popleft()
        def falling(q):
            if len(q)<3 or t-q[-1][0]>1.6: return False
            seq=list(q)[::-1]
            for i in range(1,len(seq)):
                dt=seq[0][0]-seq[i][0]
                drop=seq[i][1]-seq[0][1]
                if seq[i][1]<seq[i-1][1] or seq[i-1][0]-seq[i][0]>1.6 or drop>dt+1: break
                if i>=2 and dt>=1.2 and drop>=2: return True
            return False
        stationary=(len(self.game)>=3 and t-self.game[-1][0]<=1.2 and
            self.game[-1][0]-self.game[0][0]>=1.4 and
            len({c for at,c in self.game if t-at<=2.6})==1 and
            any(1.4<=t-at<=2.6 for at,c in self.game))
        if stationary and not self.mode:
            self.stopped=t,self.game[-1][1]
        if self.mode is None and t>=self.lock and self.total is not None:
            if self.end and 0<t-self.end[0]<35 and falling(self.game):
                n=self.game[-1][1]
                if 75<=n<=120 or 630<=n<=1200:
                    period=self.end[1]
                    self.mode='HALBZEIT' if period==2 or n>600 else 'VIERTELPAUSE'
                    if period: self.splits[period]=self.total
                    self.source='game'
                    self.end=None
            # Some halls use the main display for the timeout. A preceding
            # stable game clock and a distinct jump to 60 are both required.
            if (not self.mode and self.stopped and t-self.stopped[0]<7
                and abs(self.stopped[1]-60)>8 and falling(self.game)
                and any(59<=c<=60 and at>self.stopped[0] for at,c in self.game)
                and 51<=self.game[-1][1]<=58):
                self.mode='AUSZEIT'
                self.source='game'
            if not self.mode and stationary and falling(self.shot) and 25<self.shot[-1][1]<=60:
                self.mode='AUSZEIT'
                self.source='shot'
                self.frozen=self.game[-1][1]
            if self.mode: self.started=t
        if not self.mode: return None
        q=self.shot if self.source=='shot' else self.game
        if not q or t-q[-1][0]>1.6 or (self.source=='shot' and
            (not self.game or t-self.game[-1][0]>1.5 or self.game[-1][1]!=self.frozen)):
            self.stop(t)
            return None
        at,n=q[-1]
        if self.last is None:
            self.last=(at,n)
            self.deadline=t+n+2
        old_t,old=self.last
        if (n>old or old-n>at-old_t+1.1 or t-old_t>2.8 or n<=7 or t>=self.deadline
            or (self.source=='shot' and n in (14,24) and old-n>=2)):
            self.stop(t)
            return None
        if n!=old:self.last=at,n
        return self.mode,n,self.total,self.period,dict(self.splits)

def render(state,home,away):
    from PIL import Image,ImageDraw,ImageFont
    mode,n,(a,b),period,splits=state
    im=Image.new('RGB',(1920,1080),'#06162b')
    d=ImageDraw.Draw(im)
    cyan='#38e1de'
    d.rectangle((0,0,1919,12),fill=cyan)
    d.polygon([(0,1080),(0,600),(380,1080)],fill='#0a2746')
    d.polygon([(1920,0),(1920,510),(1540,0)],fill='#0a2746')
    def label(x,y,msg,size,color='white',width=1650):
        while True:
            font=ImageFont.truetype('DejaVuSans-Bold.ttf',size)
            if d.textlength(msg,font=font)<width or size<=16:break
            size-=2
        d.text((x,y),msg,font=font,anchor='mm',fill=color)
    label(960,100,'SHARKS  /  TV',42,cyan)
    label(960,213,mode,81)
    for x,name,score in [(550,home,a),(1370,away,b)]:
        label(x,355,name.upper(),53,cyan,730)
        label(x,507,str(score),202)
    label(960,495,'–',85,'#7494ad')
    d.line((265,655,1655,655),fill='#33516b',width=3)
    detail=[]
    for p,(x,y) in sorted(splits.items()):
        if p==1 or p-1 in splits:
            u,v=splits.get(p-1,(0,0))
            if x>=u and y>=v:detail.append(f'Q{p}   {x-u} : {y-v}')
    if not detail:
        detail=[f'Viertel {period}' if period else 'Spielstand', f'Differenz   {abs(a-b)}']
    label(960,723,'      /      '.join(detail),39,'#b3c9df')
    label(960,864,f'{n//60:02}:{n%60:02}',127,cyan)
    label(960,993,'VERBLEIBENDE PAUSENZEIT',28)
    return im

def i420(im):
    import numpy as np
    y,u,v=im.convert('YCbCr').split()
    def plane(pic,scale):
        return (np.asarray(pic,dtype=np.float32)*(scale/255)+16.5).astype('uint8').tobytes()
    return plane(y,219)+plane(u.resize((960,540)),224)+plane(v.resize((960,540)),224)

def main():
    parser=argparse.ArgumentParser()
    parser.add_argument('log',type=Path)
    parser.add_argument('card',type=Path)
    parser.add_argument('--home',default='Schapen Sharks')
    parser.add_argument('--away',default='Gast')
    a=parser.parse_args()
    from pair_control import Control
    control=Control()
    controller=Breaks()
    card=a.card
    tmp=card.with_name(card.name+'.part')
    last=None
    seen=0
    def clear():
        nonlocal last
        if last is not None:
            card.unlink(missing_ok=True)
            last=None
    try:
        with a.log.open() as f:
            f.seek(0,2)
            line=''
            while True:
                chunk=f.readline()
                if not chunk:
                    if time.monotonic()-seen>1.5:clear()
                    time.sleep(.04)
                    continue
                line+=chunk
                if not line.endswith('\n'):continue
                try:
                    frame=json.loads(line)
                    state=controller.update(frame)
                    control.update(frame,state)
                except (ValueError,TypeError,KeyError):
                    controller=Breaks()
                    state=None
                line=''
                seen=time.monotonic()
                if not state:clear()
                elif state!=last:
                    tmp.write_bytes(i420(render(state,a.home,a.away)))
                    os.replace(tmp,card)
                    last=state
                elif not card.exists():last=None
                elif time.time()-card.stat().st_mtime>.45:os.utime(card,None)
    finally:
        clear()
        tmp.unlink(missing_ok=True)

if __name__=='__main__':main()
