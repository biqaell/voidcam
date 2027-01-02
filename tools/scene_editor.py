"""Local top-down set editor for Voidcam. Uses Python's standard library."""
import argparse
import json
import math
from pathlib import Path
import subprocess
import tempfile
import tkinter as tk
from tkinter import filedialog, messagebox, ttk

SCALE = 28
FIELDS = ('x','y','z','width','height','depth','yaw')
TRACKS = {'Transform':('x','y','z','yaw'), 'Size':('width','height','depth'), 'Color':('color',)}
EASINGS = ('Linear','Sine','Constant')

DEFAULT = {
    'eye':[8,7,12], 'focus':[0,1,0], 'end_eye':[6,6,10], 'end_focus':[0,1,0], 'duration':2,
    'parts':[
        {'name':'Floor','x':0,'y':-.25,'z':0,'width':18,'height':.5,'depth':18,'yaw':0,'color':'#545e6e'},
        {'name':'Stone block','x':0,'y':1,'z':0,'width':2,'height':2,'depth':2,'yaw':20,'color':'#ce8c52'},
    ],
}


def number(value):
    n=float(value)
    if not math.isfinite(n) or abs(n)>10000:
        raise ValueError('Coordinates must be finite and between -10000 and 10000')
    return n


def vector(values):
    x,y,z=map(number,values)
    return f'Vector3.new({x},{y},{z})'


def checked_part(part):
    row={field:number(part[field]) for field in FIELDS}
    if min(row['width'],row['height'],row['depth'])<=0:
        raise ValueError('Dimensions must be positive')
    name=part['name']
    color=part['color']
    if not isinstance(name,str) or not 1<=len(name)<=80 or any(ord(c)<32 for c in name):
        raise ValueError('Set a part name of 1 to 80 characters')
    if not isinstance(color,str) or len(color)!=7 or not color.startswith('#'):
        raise ValueError('Use a six-digit hex colour')
    int(color[1:],16)
    tracks=part.get('tracks',{})
    if not isinstance(tracks,dict) or not set(tracks)<=TRACKS.keys():
        raise ValueError('Unknown object track')
    return dict(row,name=name,color=color,**({'tracks':tracks} if tracks else {}))


def colour(value):
    if not isinstance(value,str) or len(value)!=7 or not value.startswith('#'):
        raise ValueError('Use a six-digit hex colour')
    return tuple(int(value[i:i+2],16) for i in (1,3,5))


def track_value(track, row):
    if track=='Color':
        r,g,b=colour(row['color'])
        return f'Color3.fromRGB({r},{g},{b})'
    values=[number(row[field]) for field in TRACKS[track]]
    if track=='Size':
        if min(values)<=0:
            raise ValueError('Keyframed dimensions must be positive')
        return vector(values)
    x,y,z,yaw=values
    return f'CFrame.new({x},{y},{z})*CFrame.Angles(0,math.rad({yaw}),0)'


def keyframes(part, track, duration):
    frames=[]
    for key in part.get('tracks',{}).get(track,[]):
        t=number(key['time'])
        easing=key.get('easing','Linear')
        if not 0<=t<=duration or easing not in EASINGS:
            raise ValueError('Keyframe time or easing is invalid')
        frames.append((t,track_value(track,key),easing))
    frames.sort()
    if len({t for t,_,_ in frames})!=len(frames):
        raise ValueError('A track can only have one key at each time')
    if frames and frames[0][0]>0:
        frames.insert(0,(0,track_value(track,part),'Linear'))
    return frames


def export(scene):
    eye,focus=vector(scene['eye']),vector(scene['focus'])
    end_eye=vector(scene.get('end_eye',scene['eye']))
    end_focus=vector(scene.get('end_focus',scene['focus']))
    duration=number(scene.get('duration',1))
    if eye==focus or end_eye==end_focus:
        raise ValueError('Camera position and focus must differ')
    if not 0.1<=duration<=600:
        raise ValueError('Duration must be between 0.1 and 600 seconds')
    parts=[checked_part(p) for p in scene['parts']]
    if not 1<=len(parts)<=1000:
        raise ValueError('A scene needs between 1 and 1000 parts')
    lines=[f'Stage.Duration={duration}', 'local move=Timeline.new()',
           f'workspace.CurrentCamera.CFrame=CFrame.lookAt({eye},{focus})']
    if (eye,focus)!=(end_eye,end_focus):
        lines.extend([
            'move:Keys(workspace.CurrentCamera,"CFrame",{',
            f'    {{0,CFrame.lookAt({eye},{focus}),"Sine"}},',
            f'    {{{duration},CFrame.lookAt({end_eye},{end_focus})}},',
            '})',
        ])
    for part in parts:
        r,g,b=(int(part['color'][i:i+2],16) for i in (1,3,5))
        lines.extend([
            'do',
            '    local p=Instance.new("Part",workspace)',
            '    p.Anchored=true',
            '    p.Name='+json.dumps(part['name'],ensure_ascii=False),
            '    p.Size='+vector([part['width'],part['height'],part['depth']]),
            f'    p.CFrame=CFrame.new({part["x"]},{part["y"]},{part["z"]})*CFrame.Angles(0,math.rad({part["yaw"]}),0)',
            f'    p.Color=Color3.fromRGB({r},{g},{b})',
        ])
        for track in TRACKS:
            frames=keyframes(part,track,duration)
            if frames:
                prop = 'CFrame' if track=='Transform' else track
                lines.append(f'    move:Keys(p,"{prop}",{{')
                lines.extend(f'        {{{t},{value},"{easing}"}},' for t,value,easing in frames)
                lines.append('    })')
        lines.append('end')
    lines.append('move:Play()')
    return '\n'.join(lines)+'\n'


class Editor:
    def __init__(self, root, exe):
        self.root=root
        self.exe=exe
        self.scene=json.loads(json.dumps(DEFAULT))
        self.active=1
        self.preview_dir=tempfile.TemporaryDirectory(prefix='voidcam-editor-')
        self.process=None
        self.preview_time=0
        self.track=tk.StringVar(value='Transform')
        self.easing=tk.StringVar(value='Sine')
        root.title('Voidcam Set Editor')
        toolbar=ttk.Frame(root,padding=8)
        toolbar.pack(fill='x')
        actions=[('Open',self.open),('Save',self.save),('Export Luau',self.save_luau),
                 ('Add block',self.add),('Remove',self.remove),('Preview',self.preview)]
        for label,action in actions:
            ttk.Button(toolbar,text=label,command=action).pack(side='left',padx=3)
        panel=ttk.Frame(root,padding=8)
        panel.pack(side='right',fill='y')
        self.variables={}
        for name in ('name',*FIELDS,'color','eye','focus','end_eye','end_focus','duration','preview_time'):
            ttk.Label(panel,text=name.capitalize()).pack(anchor='w')
            variable=tk.StringVar()
            self.variables[name]=variable
            entry=ttk.Entry(panel,textvariable=variable,width=21)
            entry.pack(fill='x')
            entry.bind('<Return>',lambda event:self.apply())
        ttk.Button(panel,text='Apply',command=self.apply).pack(fill='x',pady=6)
        self.canvas=tk.Canvas(root,width=590,height=490,background='#222b38',highlightthickness=0)
        self.canvas.pack(fill='both',expand=True,padx=(8,0),pady=8)
        self.canvas.bind('<Configure>',lambda event:self.draw())
        self.canvas.bind('<Button-1>',self.select)
        self.canvas.bind('<B1-Motion>',self.drag)
        keys=ttk.Frame(root,padding=8)
        keys.pack(fill='x')
        ttk.Label(keys,text='Object keys').pack(side='left',padx=(0,8))
        selector=ttk.Combobox(keys,textvariable=self.track,values=list(TRACKS),state='readonly',width=11)
        selector.pack(side='left')
        selector.bind('<<ComboboxSelected>>',lambda event:self.refresh_keys())
        ttk.Combobox(keys,textvariable=self.easing,values=EASINGS,state='readonly',width=10).pack(side='left')
        ttk.Button(keys,text='Add / replace at preview time',command=self.store_key).pack(side='left',padx=4)
        ttk.Button(keys,text='Remove key',command=self.drop_key).pack(side='left')
        self.keys=tk.Listbox(root,height=3,exportselection=False)
        self.keys.pack(fill='x',padx=8)
        self.keys.bind('<Double-Button-1>',lambda event:self.seek_key())
        self.status=tk.StringVar(value='Click a part to select it. Drag to move on the ground plane.')
        ttk.Label(root,textvariable=self.status,padding=8).pack(fill='x')
        root.protocol('WM_DELETE_WINDOW',self.close)
        self.fields()

    def coordinates(self,x,z):
        return self.canvas.winfo_width()/2+x*SCALE,self.canvas.winfo_height()/2+z*SCALE

    def fields(self):
        part=self.scene['parts'][self.active]
        for name,variable in self.variables.items():
            if name in ('eye','focus','end_eye','end_focus'):
                base = 'eye' if name.endswith('eye') else 'focus'
                variable.set(', '.join(map(str,self.scene.get(name,self.scene[base]))))
            elif name=='duration':
                variable.set(self.scene.get('duration',1))
            elif name=='preview_time':
                variable.set(self.preview_time)
            else:
                variable.set(part[name])
        self.draw()
        self.refresh_keys()

    def draw(self):
        self.canvas.delete('all')
        width,height=self.canvas.winfo_width(),self.canvas.winfo_height()
        cx,cy=self.coordinates(0,0)
        for x in range(int(cx)%SCALE,width,SCALE):
            self.canvas.create_line(x,0,x,height,fill='#344153')
        for y in range(int(cy)%SCALE,height,SCALE):
            self.canvas.create_line(0,y,width,y,fill='#344153')
        for i,part in enumerate(self.scene['parts']):
            angle=math.radians(part['yaw'])
            cos,sin=math.cos(angle),math.sin(angle)
            w,d=part['width']/2,part['depth']/2
            points=[self.coordinates(part['x']+x*cos+z*sin,part['z']-x*sin+z*cos)
                    for x,z in [(-w,-d),(w,-d),(w,d),(-w,d)]]
            self.canvas.create_polygon(*[n for xy in points for n in xy],fill=part['color'],
                outline='#fbc17b' if i==self.active else '#131b25',width=2,tags=(f'part{i}',))
        eye=self.scene['eye']
        focus=self.scene['focus']
        self.canvas.create_line(*self.coordinates(eye[0],eye[2]),*self.coordinates(focus[0],focus[2]),
                                fill='#f4e3c5',width=2,arrow='last')
        self.canvas.create_text(12,13,text='Top view   X ?   Z ?',anchor='nw',fill='#ddd8cf')

    def select(self,event):
        for item in reversed(self.canvas.find_overlapping(event.x,event.y,event.x,event.y)):
            tags=self.canvas.gettags(item)
            if tags and tags[0].startswith('part'):
                self.active=int(tags[0][4:])
                self.anchor=(event.x,event.y,self.scene['parts'][self.active]['x'],self.scene['parts'][self.active]['z'])
                self.fields()
                return
        self.anchor=None

    def drag(self,event):
        anchor=getattr(self,'anchor',None)
        if anchor:
            x,z,px,pz=anchor
            part=self.scene['parts'][self.active]
            part['x']=round(px+(event.x-x)/SCALE,2)
            part['z']=round(pz+(event.y-z)/SCALE,2)
            self.fields()

    def apply(self):
        try:
            current={name:v.get() for name,v in self.variables.items()}
            part=checked_part(dict(current,tracks=self.scene['parts'][self.active].get('tracks',{})))
            camera={name:list(map(number,current[name].split(','))) for name in ('eye','focus','end_eye','end_focus')}
            camera['duration']=number(current['duration'])
            preview_time=number(current['preview_time'])
            if not 0<=preview_time<camera['duration']:
                raise ValueError('Preview time must lie inside the scene')
            prospective=dict(self.scene,**camera,parts=self.scene['parts'].copy())
            prospective['parts'][self.active]=part
            export(prospective)
            self.scene=prospective
            self.preview_time=preview_time
            self.fields()
            return True
        except (ValueError,TypeError,KeyError) as error:
            self.status.set(str(error))
            return False

    def active_keys(self):
        part=self.scene['parts'][self.active]
        return part.get('tracks',{}).get(self.track.get(),[])

    def refresh_keys(self):
        self.keys.delete(0,'end')
        for key in self.active_keys():
            self.keys.insert('end',f"{key['time']:7.3f} s   {key['easing']}")

    def store_key(self):
        track=self.track.get()
        try:
            t=number(self.variables['preview_time'].get())
            if not 0<=t<number(self.scene.get('duration',1)):
                raise ValueError('Key time must lie inside the scene')
            key={'time':t,'easing':self.easing.get()}
            key.update({f:self.variables[f].get() for f in TRACKS[track]})
            track_value(track,key)
            part=self.scene['parts'][self.active]
            keys=part.setdefault('tracks',{}).setdefault(track,[])
            keys[:]=sorted([k for k in keys if k['time']!=t]+[key],key=lambda k:k['time'])
            self.preview_time=t
            self.refresh_keys()
            self.status.set(f'{track} key saved at {t:.3f} s')
        except (TypeError,ValueError) as error:
            self.status.set(str(error))

    def drop_key(self):
        selection=self.keys.curselection()
        if selection:
            del self.active_keys()[selection[0]]
            self.refresh_keys()

    def seek_key(self):
        selection=self.keys.curselection()
        if selection:
            key=self.active_keys()[selection[0]]
            self.preview_time=key['time']
            self.variables['preview_time'].set(self.preview_time)
            for field in TRACKS[self.track.get()]:
                self.variables[field].set(key[field])
            self.easing.set(key['easing'])

    def add(self):
        if self.apply() and len(self.scene['parts'])<1000:
            self.scene['parts'].append(dict(DEFAULT['parts'][1],name='New block',x=2))
            self.active=len(self.scene['parts'])-1
            self.fields()

    def remove(self):
        if len(self.scene['parts'])>1:
            self.scene['parts'].pop(self.active)
            self.active=min(self.active,len(self.scene['parts'])-1)
            self.fields()

    def open(self):
        path=filedialog.askopenfilename(filetypes=[('Voidcam scene','*.json')])
        if path:
            try:
                scene=json.loads(Path(path).read_text(encoding='utf-8-sig'))
                export(scene)
                self.scene=dict(scene,parts=[checked_part(p) for p in scene['parts']])
                self.active=0
                self.preview_time=0
                self.fields()
            except (OSError,ValueError,TypeError,KeyError) as error:
                messagebox.showerror('Unable to open scene',str(error))

    def write(self, extension, content):
        path=filedialog.asksaveasfilename(defaultextension=extension)
        if path:
            try:
                destination=Path(path)
                with tempfile.TemporaryDirectory(dir=destination.parent) as folder:
                    staged=Path(folder)/destination.name
                    staged.write_text(content,encoding='utf8')
                    staged.replace(destination)
                self.status.set(f'Saved {destination.name}')
            except OSError as error:
                messagebox.showerror('Unable to save scene',str(error))

    def save(self):
        self.write('.json',json.dumps(self.scene,indent=2)+'\n')

    def save_luau(self):
        self.write('.luau',export(self.scene))

    def preview(self):
        if self.process is not None:
            return
        try:
            self.preview_time=number(self.variables['preview_time'].get())
            if not 0<=self.preview_time<number(self.scene.get('duration',1)):
                raise ValueError('Preview time must lie inside the scene')
            code=export(self.scene)
        except (TypeError,ValueError,KeyError) as error:
            self.status.set(str(error))
            return
        temp=Path(self.preview_dir.name)
        (temp/'preview.png').unlink(missing_ok=True)
        (temp/'scene.luau').write_text(code,encoding='utf8')
        self.log=(temp/'preview.log').open('wb')
        try:
            self.process=subprocess.Popen([self.exe,'shot',temp/'scene.luau','--time',str(self.preview_time),
                '--size','640x360','-o',temp/'preview.png'],stdout=self.log,stderr=subprocess.STDOUT,
                creationflags=getattr(subprocess,'CREATE_NO_WINDOW',0))
        except OSError as error:
            self.log.close()
            self.status.set(str(error))
            return
        self.status.set('Rendering preview?')
        self.root.after(100,self.poll)

    def poll(self):
        code=self.process.poll()
        if code is None:
            self.root.after(100,self.poll)
            return
        self.process=None
        self.log.close()
        temp=Path(self.preview_dir.name)
        if code or not (temp/'preview.png').is_file():
            self.status.set((temp/'preview.log').read_text(errors='replace')[-300:])
            return
        window=tk.Toplevel(self.root)
        window.title('Voidcam preview')
        picture=tk.PhotoImage(file=temp/'preview.png')
        label=ttk.Label(window,image=picture)
        label.image=picture
        label.pack()
        self.status.set('Preview ready')

    def close(self):
        if self.process is not None:
            self.process.terminate()
            self.process.wait()
            self.log.close()
        self.preview_dir.cleanup()
        self.root.destroy()


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe',type=Path)
    parser.add_argument('--export',type=Path,help='Example set as Luau, without launching the editor')
    args=parser.parse_args()
    if args.export:
        with args.export.open('x',encoding='utf8') as output:
            output.write(export(DEFAULT))
        return
    exe=args.exe or Path(__file__).resolve().parents[1]/'target'/'release'/'voidcam.exe'
    root=tk.Tk()
    Editor(root,exe.resolve())
    root.mainloop()


if __name__=='__main__':
    main()
