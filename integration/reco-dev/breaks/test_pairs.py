import unittest
from pair_control import Gate

class Recording(unittest.TestCase):
    def setUp(self):self.g=Gate()
    def step(self,t,c=342,card=None,events=()):
        return self.g.update({'t':t,'scoreboard':{'clock':c},'events':events},card)
    def test_running(self):
        for i in range(120):self.assertEqual(self.step(i/4,600-i//4),'record')
    def test_hold(self):
        for i in range(12):self.assertEqual(self.step(i/4),'record')
        self.assertEqual(self.step(3),'hold')
        self.assertEqual(self.step(3.2,341),'record')
    def test_free_throws(self):
        for i in range(5):self.step(i)
        self.assertEqual(self.step(5,events=[{'type':'scene','kind':'free_throw'}]),'record')
        for i in range(6,23):self.assertEqual(self.step(i),'record')
        self.assertEqual(self.step(23),'hold')
    def test_substitution(self):
        for i in range(5):self.step(i)
        self.assertEqual(self.step(5,events=[{'type':'sub'}]),'low')
        self.assertEqual(self.step(6,341),'record')
    def test_timeout_and_early_restart(self):
        for i in range(20):self.assertEqual(self.step(i,card=True),'pause')
        for i in range(20,30):self.assertEqual(self.step(i),'record')
    def test_missing(self):
        for i in range(5):self.step(i)
        self.assertEqual(self.step(5,None),'record')
        self.assertEqual(self.step(6),'record')
        self.assertEqual(self.step(16),'record')
    def test_no_sample(self):
        for i in range(5):self.step(i)
        self.assertEqual(self.g.update({'t':5.4},None),'record')

if __name__=='__main__':unittest.main()
