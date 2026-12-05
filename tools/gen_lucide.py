import math, re, urllib.request, sys

VERSION = "0.469.0"
BASE = f"https://unpkg.com/lucide-static@{VERSION}/icons/"

MAP = {
 "ChevronLeft":"chevron-left","ChevronRight":"chevron-right","ChevronDown":"chevron-down",
 "Plus":"plus","Close":"x","Help":"circle-help","Layout":"layout-dashboard","Tree":"list-tree",
 "Material":"swatch-book","Search":"search","Settings":"settings","Key":"key-round","Home":"house",
 "Frame":"scan","FrameSelected":"scan-eye","Grid":"grid-3x3","Wireframe":"circle-dashed","Shaded":"circle",
 "ViewTop":"box","ViewFront":"box","ViewRight":"box","Select":"mouse-pointer-2","Move":"move-3d",
 "Rotate":"rotate-3d","Scale":"scale-3d","Box":"box","Sphere":"globe","Tube":"cylinder","Torus":"donut",
 "Null":"crosshair","Line":"minus","Circle":"circle","Curve":"spline","Pencil":"pen-tool","Path":"route",
 "Spray":"spray-can","Text":"type","Polyhedron":"gem","Camera":"camera","PointLight":"lightbulb",
 "SpotLight":"flashlight","AreaLight":"rectangle-horizontal","GeometryLight":"box","VolumeLight":"cylinder",
 "DistantLight":"sun","EnvironmentLight":"globe","SkyLight":"cloud-sun","GlLight":"zap",
 "CausticLight":"sparkles","PortalLight":"door-open","AmbientLight":"sun-medium","Magnet":"magnet",
 "Group":"group","CopyToPoints":"copy","Hand":"hand","Snap":"shuffle","Speaker":"volume-2","Loop":"repeat-2",
 "Compass":"compass","Globe":"globe","Build":"hexagon","Play":"play","Pause":"pause","ToStart":"skip-back",
 "StepBack":"step-back","StepForward":"step-forward","ToEnd":"skip-forward",
}

def fetch(slug):
    req = urllib.request.Request(BASE + slug + ".svg", headers={"User-Agent":"curl/8"})
    with urllib.request.urlopen(req, timeout=30) as r:
        return r.read().decode()

NUM = r"[-+]?(?:\d*\.\d+|\d+\.?)(?:[eE][-+]?\d+)?"
def nums(s):
    return [float(x) for x in re.findall(NUM, s)]

def bez(p0, p1, p2, p3, n=16):
    out=[]
    for i in range(1,n+1):
        t=i/n; u=1-t
        out.append((u*u*u*p0[0]+3*u*u*t*p1[0]+3*u*t*t*p2[0]+t*t*t*p3[0],
                    u*u*u*p0[1]+3*u*u*t*p1[1]+3*u*t*t*p2[1]+t*t*t*p3[1]))
    return out

def quad(p0, p1, p2, n=12):
    out=[]
    for i in range(1,n+1):
        t=i/n; u=1-t
        out.append((u*u*p0[0]+2*u*t*p1[0]+t*t*p2[0], u*u*p0[1]+2*u*t*p1[1]+t*t*p2[1]))
    return out

def arc(p0, rx, ry, rot, large, sweep, p1):
    # SVG endpoint -> center parameterization (spec F.6.5)
    if rx == 0 or ry == 0 or (p0[0]==p1[0] and p0[1]==p1[1]):
        return [p1]
    phi = math.radians(rot % 360)
    dx=(p0[0]-p1[0])/2; dy=(p0[1]-p1[1])/2
    x1= math.cos(phi)*dx + math.sin(phi)*dy
    y1=-math.sin(phi)*dx + math.cos(phi)*dy
    rx=abs(rx); ry=abs(ry)
    lam=x1*x1/(rx*rx)+y1*y1/(ry*ry)
    if lam>1: rx*=math.sqrt(lam); ry*=math.sqrt(lam)
    sign=-1 if large==sweep else 1
    num=rx*rx*ry*ry-rx*rx*y1*y1-ry*ry*x1*x1
    den=rx*rx*y1*y1+ry*ry*x1*x1
    coef=sign*math.sqrt(max(0,num/den)) if den>0 else 0
    cx1=coef*(rx*y1/ry); cy1=coef*(-ry*x1/rx)
    cx=math.cos(phi)*cx1-math.sin(phi)*cy1+(p0[0]+p1[0])/2
    cy=math.sin(phi)*cx1+math.cos(phi)*cy1+(p0[1]+p1[1])/2
    def ang(u,v,w):
        d=(u[0]-w[0])*(v[0]-w[0])+(u[1]-w[1])*(v[1]-w[1])
        l=math.hypot(u[0]-w[0],u[1]-w[1])*math.hypot(v[0]-w[0],v[1]-w[1])
        return math.copysign(math.acos(max(-1,min(1,d/l))) if l else 0, (u[0]-w[0])*(v[1]-w[1])-(u[1]-w[1])*(v[0]-w[0]))
    theta1=ang((1,0),((x1-cx1)/rx,(y1-cy1)/ry),(0,0))
    dtheta=ang(((x1-cx1)/rx,(y1-cy1)/ry),((-x1-cx1)/rx,(-y1-cy1)/ry),(0,0))%(2*math.pi)
    if not sweep and dtheta>0: dtheta-=2*math.pi
    if sweep and dtheta<0: dtheta+=2*math.pi
    steps=max(8,min(48,int(abs(dtheta)*max(rx,ry)/0.4)))
    pts=[]
    for i in range(1,steps+1):
        t=theta1+dtheta*i/steps
        x=rx*math.cos(t); y=ry*math.sin(t)
        pts.append((math.cos(phi)*x-math.sin(phi)*y+cx, math.sin(phi)*x+math.cos(phi)*y+cy))
    return pts

def parse_path(d):
    toks=re.findall(r"[MmLlHhVvCcSsQqTtAaZz]|"+NUM, d)
    subpaths=[]; cur=None; start=None; last_ctrl=None; last_cmd=None; closed=False
    i=0; cmd=None
    def take(k):
        nonlocal i
        vals=[float(v) for v in toks[i:i+k]]; i+=k; return vals
    while i < len(toks):
        if re.match(r"^[A-Za-z]$", toks[i]):
            cmd=toks[i]; i+=1
            if cmd in "Zz":
                if cur: subpaths.append((cur, True)); cur=None
                last_cmd='Z'; continue
        if cur is None:
            if cmd in "Mm":
                x,y=take(2)
                if cmd=='m' and start: x+=start[0]; y+=start[1]
                cur=[(x,y)]; start=(x,y)
                cmd='l' if cmd=='m' else 'L'
            else: break
            continue
        rel = cmd.islower(); C=cmd.upper()
        if C=='M':
            x,y=take(2)
            if rel: x+=cur[-1][0]; y+=cur[-1][1]
            subpaths.append((cur, False)); cur=[(x,y)]; start=(x,y); cmd='l' if rel else 'L'; last_ctrl=None
        elif C=='L':
            x,y=take(2)
            if rel: x+=cur[-1][0]; y+=cur[-1][1]
            cur.append((x,y)); last_ctrl=None
        elif C=='H':
            (x,)=take(1)
            x = x+cur[-1][0] if rel else x
            cur.append((x,cur[-1][1])); last_ctrl=None
        elif C=='V':
            (y,)=take(1)
            y = y+cur[-1][1] if rel else y
            cur.append((cur[-1][0],y)); last_ctrl=None
        elif C in 'CS':
            if C=='C':
                vals=take(6); c1=(vals[0],vals[1]); c2=(vals[2],vals[3]); end=(vals[4],vals[5])
            else:
                vals=take(4); c2=(vals[0],vals[1]); end=(vals[2],vals[3])
                if last_ctrl and last_cmd in 'CS': c1=(2*cur[-1][0]-last_ctrl[0], 2*cur[-1][1]-last_ctrl[1])
                else: c1=cur[-1]
            if rel: c1=(c1[0]+cur[-1][0],c1[1]+cur[-1][1]); c2=(c2[0]+cur[-1][0],c2[1]+cur[-1][1]); end=(end[0]+cur[-1][0],end[1]+cur[-1][1])
            cur += bez(cur[-1],c1,c2,end); last_ctrl=c2
        elif C in 'QT':
            if C=='Q': vals=take(4); c=(vals[0],vals[1]); end=(vals[2],vals[3])
            else: vals=take(2); end=(vals[0],vals[1])
            if rel: end=(end[0]+cur[-1][0],end[1]+cur[-1][1])
            if C=='T':
                if last_ctrl and last_cmd in 'QT': c=(2*cur[-1][0]-last_ctrl[0], 2*cur[-1][1]-last_ctrl[1])
                else: c=cur[-1]
            elif rel: c=(c[0]+cur[-1][0],c[1]+cur[-1][1])
            cur += quad(cur[-1],c,end); last_ctrl=c
        elif C=='A':
            rx,ry,rot,large,sweep,x,y=take(7)
            end=(x,y)
            if rel: end=(end[0]+cur[-1][0],end[1]+cur[-1][1])
            cur += arc(cur[-1],rx,ry,rot,int(large)!=0,int(sweep)!=0,end); last_ctrl=None
        else: break
        last_cmd=C
    if cur:
        subpaths.append((cur, False))
    # round and dedupe
    out=[]
    for pts, closed in subpaths:
        pts=[(round(x,2),round(y,2)) for x,y in pts]
        ded=[]
        for p in pts:
            if not ded or abs(ded[-1][0]-p[0])>1e-6 or abs(ded[-1][1]-p[1])>1e-6: ded.append(p)
        if closed and len(ded)>1: ded.append(ded[0])
        if len(ded)>1: out.append(ded)
    return out

ATTR = lambda tag, attr: re.search(attr+r'\s*=\s*"([^"]*)"', tag)
def parse_svg(svg):
    shapes=[]
    for m in re.finditer(r"<(path|circle|ellipse|rect|line|polyline|polygon)\b([^>]*)/?>", svg):
        kind=m.group(1)
        t=m.group(0)
        if kind=='path':
            d=ATTR(t,'d')
            if d: shapes += parse_path(d.group(1))
        elif kind=='circle':
            cx=float(ATTR(t,'cx').group(1)); cy=float(ATTR(t,'cy').group(1)); r=float(ATTR(t,'r').group(1))
            pts=[(cx+r*math.cos(a),cy+r*math.sin(a)) for a in [i/32*2*math.pi for i in range(33)]]
            shapes.append(pts)
        elif kind=='ellipse':
            cx=float(ATTR(t,'cx').group(1)); cy=float(ATTR(t,'cy').group(1)); rx=float(ATTR(t,'rx').group(1)); ry=float(ATTR(t,'ry').group(1))
            shapes.append([(cx+rx*math.cos(a),cy+ry*math.sin(a)) for a in [i/32*2*math.pi for i in range(33)]])
        elif kind=='rect':
            x=float(ATTR(t,'x').group(1)); y=float(ATTR(t,'y').group(1)); w=float(ATTR(t,'width').group(1)); h=float(ATTR(t,'height').group(1))
            rx=float(ATTR(t,'rx').group(1)) if ATTR(t,'rx') else 0
            pts=[]
            if rx<=0: pts=[(x,y),(x+w,y),(x+w,y+h),(x,y+h),(x,y)]
            else:
                for cx,cy,a0 in [(x+w-rx,y+rx,-math.pi/2),(x+w-rx,y+h-rx,0),(x+rx,y+h-rx,math.pi/2),(x+rx,y+rx,math.pi)]:
                    pts += [(cx+rx*math.cos(a0+i/8*math.pi/2),cy+rx*math.sin(a0+i/8*math.pi/2)) for i in range(9)]
                pts.append(pts[0])
            shapes.append(pts)
        elif kind=='line':
            x1=float(ATTR(t,'x1').group(1)); y1=float(ATTR(t,'y1').group(1)); x2=float(ATTR(t,'x2').group(1)); y2=float(ATTR(t,'y2').group(1))
            shapes.append([(x1,y1),(x2,y2)])
        elif kind in ('polyline','polygon'):
            vals=nums(ATTR(t,'points').group(1)); pts=list(zip(vals[0::2],vals[1::2]))
            if kind=='polygon' and pts: pts.append(pts[0])
            if len(pts)>1: shapes.append(pts)
    return shapes

def main():
    data={}
    missing=[]
    for variant, slug in MAP.items():
        if slug in data: continue
        try:
            svg=fetch(slug)
        except Exception as e:
            missing.append((variant,slug,str(e))); continue
        data[slug]=parse_svg(svg)
        print(slug, len(data[slug]), sum(len(s) for s in data[slug]), file=sys.stderr)
    print("MISSING", missing, file=sys.stderr)
    with open('src/lucide.rs','w') as f:
        f.write("//! Lucide icon geometry, generated from lucide-static "+VERSION+".\n")
        f.write("//! Lucide is released under the ISC License — https://lucide.dev\n")
        f.write("//! Regenerate with tools/gen_lucide.py; do not edit by hand.\n")
        f.write("//\n")
        f.write("// Icon coordinates are geometry, not maths constants: `6.28` is a point on\n")
        f.write("// the 24x24 grid, not an approximation of tau.\n")
        f.write("#![allow(clippy::approx_constant, clippy::excessive_precision)]\n\n")
        f.write("pub fn paths(icon: crate::icons::Icon) -> &'static [&'static [[f32; 2]]] {\n    match icon {\n")
        for variant, slug in MAP.items():
            if slug not in data: continue
            f.write(f"        crate::icons::Icon::{variant} => &[\n")
            for sub in data[slug]:
                f.write("            &[" + ", ".join(f"[{x}, {y}]" for x,y in sub) + "],\n")
            f.write("        ],\n")
        f.write("    }\n}\n")
if __name__=='__main__': main()
