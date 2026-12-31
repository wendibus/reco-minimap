"""Synthetic calibration, perspective projection and local Chromium checks."""
import json, tempfile, unittest, math
from pathlib import Path
import numpy as np
from prepare import calibration, prepare

def header():
    anchors=[]
    for i in [0,1]:
        for x in [14*i,14*i+14]:
            for y in [0,15]:
                r=np.array([x-14.,-5.,-y-2.])
                anchors.append(dict(camera=i, court=[x,y],ray=(r/np.linalg.norm(r)).tolist()))
    return dict(projection='perspective',fps=30,size=[1920,1080],viewport=[1920,1080],
        courts=[dict(court_m=[28,15])]*2,anchors=anchors)
def example(path):
    with path.open('w') as f:
        print(json.dumps(header()),file=f)
        for i,yaw in enumerate([0,0.8,-0.8]):
            print(json.dumps(dict(frame=i,source=i,pts_us=1000000+33333*i,yaw=yaw,
                pitch=-math.atan(5/9.5),vfov=60,skipped=False,delivered=True)),file=f)

class Test(unittest.TestCase):
    def test_fit(self):
        c=calibration(header())
        self.assertLess(c['rms'],1e-8)
        np.testing.assert_allclose(c['camera'],[14,-2,5],atol=1e-7)
    def test_reject(self):
        h=header()
        for a in h['anchors']:a['court'][1]=0
        with self.assertRaises(ValueError):calibration(h)
    def test_view(self):
        from playwright.sync_api import sync_playwright
        import os
        with tempfile.TemporaryDirectory() as d,sync_playwright() as pw:
            root=Path(d)
            example(root/'views.log')
            prepare(root/'views.log',root/'index.html',Path(__file__).with_name('viewer.html'))
            browser=pw.chromium.launch(executable_path=os.getenv('CHROMIUM') or None,args=['--no-sandbox'])
            p=browser.new_page(viewport=dict(width=1320,height=800))
            errors=[]
            p.on('pageerror',lambda e: errors.append(str(e)))
            p.goto((root/'index.html').as_uri())
            self.assertFalse(errors)
            p.locator('#cover').click()
            self.assertIn('14.00 / 7.50',p.inner_text('#report'))
            self.assertTrue(p.evaluate('inside(geometry(1).rings[0]) && inside(geometry(2).rings[1])'))
            self.assertTrue(p.evaluate('geometry(0).court_polygon.length>=3'))
            p.click('#next')
            p.select_option('#mode','0')
            p.locator('#cover').click()
            self.assertAlmostEqual(p.evaluate('geometry(1).rings[0][0]'),.5,delta=.003)
            with p.expect_download() as dl:p.click('#export')
            rows=[json.loads(line) for line in dl.value.path().read_text().splitlines()]
            self.assertEqual(len(rows),4)
            self.assertEqual(rows[1]['frame'],0)
            self.assertAlmostEqual(rows[3]['t'],.066666)
            self.assertFalse(errors)
            browser.close()

if __name__=='__main__':unittest.main()
