import sys
from PIL import Image, ImageChops
import numpy as np
d=sys.argv[1]; x,y,w,h=map(int,sys.argv[2:6])
names=["0idle","1hover0","1hover40","1hover120","1hover200","2press0","2press40","2press120","3held","4left0","4left300"]
for n in names:
    try:
        a=np.asarray(Image.open(f"{d}/up-{n}.png").convert("RGB").crop((x,y,x+w,y+h))).astype(int)
        b=np.asarray(Image.open(f"{d}/ours-{n}.png").convert("RGB").crop((x,y,x+w,y+h))).astype(int)
    except Exception as e: print(n,e); continue
    diff=np.abs(a-b).max(axis=2)
    print(f"{n:10s} mean {diff.mean():.2f}  >16 {100*(diff>16).mean():.2f}%")
