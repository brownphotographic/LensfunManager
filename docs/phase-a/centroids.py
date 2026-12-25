import sys, math
from PIL import Image
def load(p):
    im=Image.open(p); return im.size, im.tobytes()
def centroid(size,b,cx,cy,R=30):
    W,H=size; sx=sy=sw=0
    for y in range(max(0,int(cy-R)),min(H,int(cy+R))):
        row=y*W
        for x in range(max(0,int(cx-R)),min(W,int(cx+R))):
            w=255-b[row+x]
            if w>40: sx+=w*x; sy+=w*y; sw+=w
    return (sx/sw,sy/sw) if sw else None
size,bn=load(sys.argv[1]); _,bl=load(sys.argv[2])
W,H=size; k=[0.003586,0.067574,0.267957]
x0,y0=0.5*W,0.5*H   # ART: img_center * fullWidth
def fwd(ux,uy,div):  # ART correctDistortion: output(undistorted) -> source(distorted)
    fx=(50/div)*max(W,H); xd=(ux-x0)/fx; yd=(uy-y0)/fx; r2=xd*xd+yd*yd
    f=1+r2*(k[0]+r2*(k[1]+r2*k[2])); return xd*f*fx+x0, yd*f*fx+y0
def inv(sx,sy,div):
    ux,uy=sx,sy
    for _ in range(30):
        px,py=fwd(ux,uy,div); ux-=px-sx; uy-=py-sy
    return ux,uy
res={35:[],36:[]}; disp=[]
for gy in range(50,H,100):
    for gx in range(50,W,100):
        s=centroid(size,bn,gx,gy)          # dot position in the uncorrected render
        if not s: continue
        m=centroid(size,bl,*inv(*s,35))
        if not m: continue
        disp.append(math.hypot(m[0]-s[0],m[1]-s[1]))
        for div in (35,36):
            p=inv(*s,div); res[div].append(math.hypot(m[0]-p[0],m[1]-p[1]))
print("dots: %d, measured LCP shift: max %.2f px, mean %.2f px"%(len(disp),max(disp),sum(disp)/len(disp)))
for div,e in res.items():
    print("÷%d model vs ART render: RMS %.3f px, max %.3f px"%(div,math.sqrt(sum(v*v for v in e)/len(e)),max(e)))
