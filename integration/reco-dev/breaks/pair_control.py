"""Control the optional dual-camera recorder. A stale command means record."""
import os
import time
from pathlib import Path

class Gate:
    def __init__(self):
        self.last = self.clock = self.since = None
        self.free_until = self.change_until = self.restart_until = -1
        self.was_break = False

    def update(self, frame, card):
        t = float(frame['t'])
        if self.last is not None and (t<self.last or t-self.last>1.5):
            self.__init__()
        for event in frame.get('events', []):
            if event.get('type')=='scene' and event.get('kind')=='free_throw':
                self.free_until=t+18
            if event.get('type')=='sub':
                self.change_until=t+8
        sample=frame.get('scoreboard')
        if sample is not None:
            c=sample.get('clock')
            if type(c) is not int or c<0:
                self.clock=self.since=None
            else:
                if c!=self.clock:self.since=t
                self.clock=c
                self.last=t
        if self.was_break and not card:self.restart_until=t+10
        self.was_break=bool(card)
        if t<self.free_until:return 'record'
        if card:return 'pause'
        if self.clock is None or t-self.last>1.2 or t<self.restart_until:return 'record'
        if t-self.since<3:return 'record'
        if t<self.change_until:return 'low'
        return 'hold'

class Control:
    def __init__(self):
        self.path=Path(os.environ['RECO_PAIR_CONTROL']) if os.environ.get('RECO_PAIR_CONTROL') else None
        self.state=None
        self.wrote=0
        self.gate=Gate()

    def update(self,frame,card):
        if not self.path:return
        state=self.gate.update(frame,card)
        now=time.monotonic()
        if state==self.state and now-self.wrote<.4:return
        tmp=self.path.with_name(self.path.name+'.part')
        tmp.write_text(state)
        os.replace(tmp,self.path)
        self.wrote=now
        self.state=state
