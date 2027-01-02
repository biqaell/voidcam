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
CAMERA = 'Camera'
ANIMATION = 'Animation'
ANIMATION_FIELDS = ('clip','speed','fade')
CAMERA_FIELDS = ('eye','focus','fov')
ASSET_SUFFIXES = ('.glb','.gltf','.rbxm','.rbxmx')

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


def asset_path(value):
    if not isinstance(value,str) or any(ord(c)<32 for c in value) or '\\' in value or ':' in value:
        raise ValueError('Use a project-relative asset path')
    path=Path(value)
    if path.is_absolute() or '..' in path.parts or path.suffix.lower() not in ASSET_SUFFIXES:
        raise ValueError('Use a GLB, glTF, RBXM or RBXMX asset inside the project folder')
    return path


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
    if not isinstance(tracks,dict) or not set(tracks)<={*TRACKS,ANIMATION}:
        raise ValueError('Unknown object track')
    checked=dict(row,name=name,color=color,**({'tracks':tracks} if tracks else {}))
    if 'asset' in part:
        if set(tracks)-{'Transform',ANIMATION}:
            raise ValueError('Imported models support Transform and Animation tracks')
        checked['asset']=asset_path(part['asset']).as_posix()
    elif ANIMATION in tracks:
        raise ValueError('Animation clips require an imported model')
    return checked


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


def animation_value(row):
    clip=row['clip'].strip()
    speed,fade=number(row.get('speed',1)),number(row.get('fade',.12))
    if len(clip)>100 or any(ord(c)<32 for c in clip):
        raise ValueError('Animation clip name is invalid')
    if not .05<=speed<=8 or not 0<=fade<=5:
        raise ValueError('Use animation speed from 0.05 to 8 and fade from 0 to 5 seconds')
    return clip,speed,fade


def animation_lines(part,duration):
    keys=part.get('tracks',{}).get(ANIMATION,[])
    if not keys:
        return []
    frames=sorted((number(key['time']),*animation_value(key)) for key in keys)
    if frames[0][0]<0 or frames[-1][0]>duration or len({f[0] for f in frames})!=len(frames):
        raise ValueError('Animation cue times must be unique and within the scene')
    lines=[
        '    local controller=assert(model:FindFirstChildWhichIsA("AnimationController",true), "Model has no AnimationController")',
        '    local animator=assert(controller:FindFirstChildOfClass("Animator"), "Model has no Animator")',
        '    local playing',
    ]
    for t,clip,speed,fade in frames:
        lines.append(f'    move:Call({t},function()')
        lines.append(f'        if playing then playing:Stop({fade}) playing=nil end')
        if clip:
            name=json.dumps(clip,ensure_ascii=False)
            lines.extend([
                f'        local clip=assert(controller:FindFirstChild({name}), "Animation clip not found")',
                '        playing=animator:LoadAnimation(clip)',
                f'        playing:Play({fade},1,{speed})',
            ])
        lines.append('    end)')
    return lines


def camera_value(row):
    eye,focus=vector(row['eye']),vector(row['focus'])
    fov=number(row.get('fov',70))
    if eye==focus or not 1<=fov<=120:
        raise ValueError('Camera needs a distinct focus and field of view from 1 to 120 degrees')
    return f'CFrame.lookAt({eye},{focus})',fov


def camera_keys(scene,duration):
    default=camera_value(scene)
    stored=[]
    for item in scene.get('camera_keys',[]):
        t,easing=number(item['time']),item.get('easing','Linear')
        if not 0<=t<=duration or easing not in EASINGS:
            raise ValueError('Camera key time or easing is invalid')
        stored.append((t,*camera_value(item),easing))
    if not stored:
        end=dict(scene,eye=scene.get('end_eye',scene['eye']),focus=scene.get('end_focus',scene['focus']))
        return [(0,*default,'Sine'),(duration,*camera_value(end),'Linear')]
    stored.sort(key=lambda key:key[0])
    if len({key[0] for key in stored})!=len(stored):
        raise ValueError('A camera track can only have one key at each time')
    if stored[0][0]>0:
        stored.insert(0,(0,*default,'Linear'))
    return stored


def export(scene):
    duration=number(scene.get('duration',1))
    if not 0.1<=duration<=600:
        raise ValueError('Duration must be between 0.1 and 600 seconds')
    parts=[checked_part(p) for p in scene['parts']]
    if not 1<=len(parts)<=1000:
        raise ValueError('A scene needs between 1 and 1000 parts')
    lines=[f'Stage.Duration={duration}', 'local move=Timeline.new()',
           'local camera=workspace.CurrentCamera']
    camera=camera_keys(scene,duration)
    for index,prop in ((1,'CFrame'),(2,'FieldOfView')):
        lines.append(f'move:Keys(camera,"{prop}",{{')
        lines.extend(f'    {{{key[0]},{key[index]},"{key[3]}"}},' for key in camera)
        lines.append('})')
    for part in parts:
        frame=track_value('Transform',part)
        name=json.dumps(part['name'],ensure_ascii=False)
        lines.append('do')
        if 'asset' in part:
            path=json.dumps(part['asset'],ensure_ascii=False)
            lines.extend([
                f'    local model=Stage:Import({path})',
                f'    model.Name={name}',
                '    for _, node in model:GetDescendants() do',
                '        if node:IsA("BasePart") then node.Anchored=true end',
                '    end',
                f'    model:PivotTo({frame})',
                '    model.Parent=workspace',
            ])
            if part.get('tracks',{}).get('Transform'):
                lines.extend([
                    '    local p=Instance.new("CFrameValue")',
                    f'    p.Value={frame}',
                    '    p:GetPropertyChangedSignal("Value"):Connect(function() model:PivotTo(p.Value) end)',
                ])
        else:
            r,g,b=colour(part['color'])
            size=track_value('Size',part)
            lines.extend([
                '    local p=Instance.new("Part",workspace)',
                '    p.Anchored=true',
                f'    p.Name={name}',
                f'    p.Size={size}',
                f'    p.CFrame={frame}',
                f'    p.Color=Color3.fromRGB({r},{g},{b})',
            ])
        lines.extend(animation_lines(part,duration))
        for track in TRACKS:
            frames=keyframes(part,track,duration)
            if frames:
                prop = ('Value' if 'asset' in part else 'CFrame') if track=='Transform' else track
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
        self.project=None
        self.preview_script=None
        self.preview_dir=tempfile.TemporaryDirectory(prefix='voidcam-editor-')
        self.process=None
        self.preview_time=0
        self.track=tk.StringVar(value='Transform')
        self.easing=tk.StringVar(value='Sine')
        root.title('Voidcam Set Editor')
        toolbar=ttk.Frame(root,padding=8)
        toolbar.pack(fill='x')
        actions=[('Open',self.open),('Save',self.save),('Export Luau',self.save_luau),
                 ('Add block',self.add),('Import model',self.import_model),('Remove',self.remove),('Preview',self.preview)]
        for label,action in actions:
            ttk.Button(toolbar,text=label,command=action).pack(side='left',padx=3)
        panel=ttk.Frame(root,padding=8)
        panel.pack(side='right',fill='y')
        self.variables={}
        for name in ('name',*FIELDS,'color','eye','focus','end_eye','end_focus','fov','duration','preview_time'):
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
        ttk.Label(keys,text='Track keys').pack(side='left',padx=(0,8))
        self.selector=ttk.Combobox(keys,textvariable=self.track,values=list(TRACKS),state='readonly',width=11)
        self.selector.pack(side='left')
        self.selector.bind('<<ComboboxSelected>>',lambda event:self.refresh_keys())
        ttk.Combobox(keys,textvariable=self.easing,values=EASINGS,state='readonly',width=10).pack(side='left')
        ttk.Button(keys,text='Add / replace at preview time',command=self.store_key).pack(side='left',padx=4)
        ttk.Button(keys,text='Remove key',command=self.drop_key).pack(side='left')
        self.animation_form=ttk.Frame(root,padding=(8,0))
        self.anim_values={}
        for label,default,width in (('clip','',22),('speed',1,6),('fade',.12,6)):
            ttk.Label(self.animation_form,text=label.capitalize()).pack(side='left',padx=(0,3))
            value=tk.StringVar(value=default)
            self.anim_values[label]=value
            ttk.Entry(self.animation_form,textvariable=value,width=width).pack(side='left',padx=(0,9))
        self.keys=tk.Listbox(root,height=3,exportselection=False)
        self.keys.pack(fill='x',padx=8)
        self.keys.bind('<Double-Button-1>',lambda event:self.seek_key())
        self.ruler=tk.Canvas(root,height=108,background='#222b38',highlightthickness=0)
        self.ruler.pack(fill='x',padx=8,pady=(4,0))
        self.ruler.bind('<Configure>',lambda event:self.draw_ruler())
        self.ruler.bind('<Button-1>',self.scrub)
        self.ruler.bind('<B1-Motion>',self.scrub)
        self.variables['preview_time'].trace_add('write',lambda *_:self.draw_ruler())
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
            elif name=='fov':
                variable.set(self.scene.get('fov',70))
            elif name=='duration':
                variable.set(self.scene.get('duration',1))
            elif name=='preview_time':
                variable.set(self.preview_time)
            else:
                variable.set(part[name])
        available=('Transform',ANIMATION,CAMERA) if 'asset' in part else (*TRACKS,CAMERA)
        self.selector.configure(values=available)
        if self.track.get() not in available:
            self.track.set('Transform')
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
            self.canvas.create_polygon(*[n for xy in points for n in xy],fill=part['color'],stipple='gray50' if 'asset' in part else '',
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
            part=checked_part(dict(self.scene['parts'][self.active],**current))
            camera={name:list(map(number,current[name].split(','))) for name in ('eye','focus','end_eye','end_focus')}
            camera['duration']=number(current['duration'])
            camera['fov']=number(current['fov'])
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
        if self.track.get()==CAMERA:
            return self.scene.get('camera_keys',[])
        return part.get('tracks',{}).get(self.track.get(),[])

    def refresh_keys(self):
        self.keys.delete(0,'end')
        if self.track.get()==ANIMATION:
            self.animation_form.pack(fill='x',before=self.keys)
        else:
            self.animation_form.pack_forget()
        for key in self.active_keys():
            label=(key['clip'] or 'Stop') if self.track.get()==ANIMATION else key['easing']
            self.keys.insert('end',f"{key['time']:7.3f} s   {label}")
        self.draw_ruler()

    def draw_ruler(self):
        self.ruler.delete('all')
        start=82
        span=max(1,self.ruler.winfo_width()-start-12)
        duration=number(self.scene.get('duration',1))
        self.ruler.create_text(start,9,text='0 s',anchor='w',fill='#c2ccd9')
        self.ruler.create_text(start+span,9,text=f'{duration:g} s',anchor='e',fill='#c2ccd9')
        part=self.scene['parts'][self.active]
        for i,track in enumerate(self.selector['values']):
            y=28+21*i
            self.ruler.create_text(8,y,text=track,anchor='w',fill='#c2ccd9')
            self.ruler.create_line(start,y,start+span,y,fill='#49576b')
            frames=self.scene.get('camera_keys',[]) if track==CAMERA else part.get('tracks',{}).get(track,[])
            for frame in frames:
                x=start+span*number(frame['time'])/duration
                self.ruler.create_polygon(x-4,y,x,y-4,x+4,y,x,y+4,fill='#fbc17b')
        try:
            time=number(self.variables['preview_time'].get())
        except ValueError:
            return
        if 0<=time<=duration:
            x=start+span*time/duration
            self.ruler.create_line(x,17,x,102,fill='#82b6f2')

    def scrub(self,event):
        duration=number(self.scene.get('duration',1))
        span=max(1,self.ruler.winfo_width()-94)
        seconds=max(0,min(duration-.001,duration*(event.x-82)/span))
        self.preview_time=round(seconds,3)
        self.variables['preview_time'].set(self.preview_time)

    def store_key(self):
        track=self.track.get()
        try:
            t=number(self.variables['preview_time'].get())
            if not 0<=t<number(self.scene.get('duration',1)):
                raise ValueError('Key time must lie inside the scene')
            key={'time':t,'easing':self.easing.get()}
            if track==CAMERA:
                key.update({f:list(map(number,self.variables[f].get().split(','))) for f in ('eye','focus')})
                key['fov']=number(self.variables['fov'].get())
                camera_value(key)
                keys=self.scene.setdefault('camera_keys',[])
            else:
                if track==ANIMATION:
                    key.update({name:v.get() for name,v in self.anim_values.items()})
                    animation_value(key)
                else:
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
            track=self.track.get()
            if track==ANIMATION:
                for name in ANIMATION_FIELDS:
                    self.anim_values[name].set(key[name])
            else:
                for field in CAMERA_FIELDS if track==CAMERA else TRACKS[track]:
                    value=key[field]
                    self.variables[field].set(', '.join(map(str,value)) if isinstance(value,list) else value)
                self.easing.set(key['easing'])

    def add(self):
        if self.apply() and len(self.scene['parts'])<1000:
            self.scene['parts'].append(dict(DEFAULT['parts'][1],name='New block',x=2))
            self.active=len(self.scene['parts'])-1
            self.fields()

    def import_model(self):
        chosen=filedialog.askopenfilename(
            initialdir=self.project,filetypes=[('3D models',' '.join('*'+ext for ext in ASSET_SUFFIXES))])
        if not chosen:
            return
        source=Path(chosen).resolve()
        project=self.project or source.parent
        try:
            relative=asset_path(source.relative_to(project).as_posix())
            if not source.is_file():
                raise ValueError('Model file is missing')
            model=checked_part(dict(DEFAULT['parts'][1],name=source.stem[:80],asset=relative.as_posix()))
            if self.apply() and len(self.scene['parts'])<1000:
                self.scene['parts'].append(model)
                self.project=project
                self.active=len(self.scene['parts'])-1
                self.fields()
        except (ValueError,OSError):
            self.status.set('Choose a supported model inside the scene folder')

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
                self.project=Path(path).resolve().parent
                self.active=0
                self.preview_time=0
                self.fields()
            except (OSError,ValueError,TypeError,KeyError) as error:
                messagebox.showerror('Unable to open scene',str(error))

    def write(self, extension):
        path=filedialog.asksaveasfilename(defaultextension=extension,initialdir=self.project)
        if path:
            try:
                destination=Path(path).resolve()
                scene=dict(self.scene,parts=[p.copy() for p in self.scene['parts']])
                for part in scene['parts']:
                    if 'asset' in part:
                        source=(self.project/asset_path(part['asset'])).resolve(strict=True)
                        try:
                            part['asset']=source.relative_to(destination.parent).as_posix()
                        except ValueError as error:
                            raise ValueError('Save beside the model assets or in an ancestor folder') from error
                code=export(scene)
                content=code if extension=='.luau' else json.dumps(scene,indent=2)+'\n'
                with tempfile.TemporaryDirectory(dir=destination.parent) as folder:
                    staged=Path(folder)/destination.name
                    staged.write_text(content,encoding='utf8')
                    staged.replace(destination)
                if extension=='.json':
                    self.project=destination.parent
                    self.scene=scene
                self.status.set(f'Saved {destination.name}')
            except (OSError,ValueError,KeyError,TypeError) as error:
                messagebox.showerror('Unable to save scene',str(error))

    def save(self):
        self.write('.json')

    def save_luau(self):
        self.write('.luau')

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
        self.log=None
        try:
            with tempfile.NamedTemporaryFile(mode='w',encoding='utf8',dir=self.project or temp,
                                             prefix='.voidcam-preview-',suffix='.luau',delete=False) as source:
                self.preview_script=Path(source.name)
                source.write(code)
            self.log=(temp/'preview.log').open('wb')
            self.process=subprocess.Popen([self.exe,'shot',self.preview_script,'--time',str(self.preview_time),
                '--size','640x360','-o',temp/'preview.png'],stdout=self.log,stderr=subprocess.STDOUT,
                creationflags=getattr(subprocess,'CREATE_NO_WINDOW',0))
        except OSError as error:
            self.clean_preview()
            self.status.set(str(error))
            return
        self.status.set('Rendering preview')
        self.root.after(100,self.poll)

    def poll(self):
        code=self.process.poll()
        if code is None:
            self.root.after(100,self.poll)
            return
        self.process=None
        self.clean_preview()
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

    def clean_preview(self):
        if self.log is not None:
            self.log.close()
            self.log=None
        if self.preview_script is not None:
            self.preview_script.unlink(missing_ok=True)
            self.preview_script=None

    def close(self):
        if self.process is not None:
            self.process.terminate()
            self.process.wait()
            self.clean_preview()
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
