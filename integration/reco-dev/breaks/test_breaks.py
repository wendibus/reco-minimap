import unittest
from breaks import Breaks,render,i420

def feed(b,t,c=312,shot=None,p=2):
    return b.update(dict(t=t,scoreboard=dict(home=42,away=38,period=p,clock=c),
                         shot_clock=dict(t=t,value=shot)))

class Tests(unittest.TestCase):
    def test_running(self):
        b=Breaks()
        for i in range(90):self.assertIsNone(feed(b,i/2,120-i//2,60-i//2))
    def test_timeout(self):
        b=Breaks()
        for i in range(106):
            state=feed(b,i/2,shot=60-i//2)
            if i>=6:self.assertEqual(state[0],'AUSZEIT')
        self.assertIsNone(feed(b,53,shot=7))
    def test_restart(self):
        b=Breaks()
        for i in range(9):state=feed(b,i/2,shot=60-i//2)
        self.assertTrue(state)
        self.assertIsNone(feed(b,4.5,311,55))
    def test_ordinary_stoppage(self):
        b=Breaks()
        for i in range(40):self.assertIsNone(feed(b,i/2,shot=24-i//2))
    def test_missing(self):
        b=Breaks()
        for i in range(10):state=feed(b,i/2,shot=60-i//2)
        self.assertTrue(state)
        self.assertIsNone(feed(b,7))
    def test_halftime(self):
        for p,start,label in [(1,120,'VIERTELPAUSE'),(2,900,'HALBZEIT')]:
            b=Breaks()
            for i,c in enumerate([1,0,0,start,start-1,start-2,start-3]):s=feed(b,i,c,p=p)
            self.assertEqual(s[0],label)
            self.assertIsNone(feed(b,7,600,p=p+1))
    def test_main_timeout(self):
        b=Breaks()
        for i,c in enumerate([312,312,312,312,60,59,58,57]):s=feed(b,i,c)
        self.assertEqual(s[0],'AUSZEIT')
        self.assertIsNone(feed(b,8,312))
    def test_fhd(self):
        im=render(('AUSZEIT',44,(40,42),2,{}),'Sharks','Gast')
        self.assertEqual(len(i420(im)),3110400)

if __name__=='__main__':unittest.main()
