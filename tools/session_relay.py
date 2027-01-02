"""Authoritative player replication and device capture for Voidcam rehearsals."""
import argparse
import ctypes
import ipaddress
import json
import math
from pathlib import Path
import secrets
import socket
import socketserver
import ssl
import sys
import threading
import time
import tkinter as tk

LIMIT = 4096
MAX_PLAYERS = 16
LEASE_SECONDS = 5.0
DIRECTIONS = {'a':(-1,0),'d':(1,0),'w':(0,-1),'s':(0,1),
              'Left':(-1,0),'Right':(1,0),'Up':(0,-1),'Down':(0,1)}


class World:
    def __init__(self,join_key=None):
        self.players = {}
        self.join_key = join_key
        self.lock = threading.Lock()
        self.last = time.monotonic()
        self.events = []
        self.origin = self.last

    def advance(self):
        now = time.monotonic()
        expired=[]
        for token,player in self.players.items():
            x,z=player['position']
            dx,dz=player['move']
            until=min(now,player['expires'])
            dt=max(0,until-self.last)
            player['position']=[max(-8,min(8,x+4*dx*dt)),max(-8,min(8,z+4*dz*dt))]
            if player['expires']<=now:
                expired.append((player['expires'],token))
        self.last = now
        for until,token in sorted(expired):
            self.record(self.players.pop(token),[0.,0.],'leave',at=until)

    def record(self, player, direction, action, at=None):
        if len(self.events) < 30000:
            moment=self.last if at is None else at
            self.events.append([round(moment-self.origin,4), player['name'], *direction,action])

    def request(self, msg):
        with self.lock:
            self.advance()
            op=msg.get('action')
            if op=='join':
                supplied=msg.get('join_key')
                if self.join_key is not None and (
                    not isinstance(supplied,str) or not supplied.isascii()
                    or not secrets.compare_digest(supplied,self.join_key)
                ):
                    raise ValueError('Join key rejected')
                name=msg.get('name')
                if not isinstance(name,str) or not name.isascii() or not name.replace('_','').isalnum() or len(name)>20:
                    raise ValueError('Use a player name of up to 20 letters, digits or underscores')
                if len(self.players)>=MAX_PLAYERS or any(p['name']==name for p in self.players.values()):
                    raise ValueError('No free slot with that name')
                token=secrets.token_urlsafe(16)
                self.players[token]={'name':name,'position':[0.,0.],'move':[0.,0.],'seq':0,
                                     'expires':self.last+LEASE_SECONDS}
                self.record(self.players[token], [0.,0.], 'join')
                return {'token':token}
            token=msg.get('token')
            if not isinstance(token,str) or token not in self.players:
                raise ValueError('Player is not joined')
            player=self.players[token]
            if op=='leave':
                self.record(player,[0.,0.],'leave')
                self.players.pop(token)
                return {}
            if op=='input':
                seq=msg.get('seq')
                if not isinstance(seq,int) or seq<1 or seq>2**31-1:
                    raise ValueError('Invalid input sequence')
                if seq>player['seq']:
                    dx,dz=map(float,msg['move'])
                    if not all(math.isfinite(v) and abs(v)<=1 for v in (dx,dz)):
                        raise ValueError('Invalid direction')
                    n=max(1,math.hypot(dx,dz))
                    player['seq']=seq
                    player['move']=[dx/n,dz/n]
                    self.record(player,player['move'],'move')
            elif op!='snapshot':
                raise ValueError('Unknown session action')
            player['expires']=self.last+LEASE_SECONDS
            return {'ack':player['seq'],'players':{
                p['name']:[round(v,6) for v in p['position']] for p in self.players.values()
            }}


class ActionHandler(socketserver.StreamRequestHandler):
    def handle(self):
        self.connection.settimeout(2.)
        try:
            data=self.rfile.readline(LIMIT+1)
            if len(data)>LIMIT or not data.endswith(b'\n'):
                return
            result=self.server.world.request(json.loads(data))
        except (ValueError,KeyError,TypeError,AttributeError) as error:
            result={'error':str(error)}
        except OSError:
            return
        try:
            self.wfile.write(json.dumps(result,allow_nan=False).encode()+b'\n')
        except OSError:
            return


class Relay(socketserver.ThreadingTCPServer):
    daemon_threads=True

    def __init__(self,port=0,address='127.0.0.1',tls=None,join_key=None):
        if not ipaddress.IPv4Address(address).is_loopback and (tls is None or not join_key):
            raise ValueError('Listening outside loopback requires TLS and a join key')
        if join_key is not None and tls is None:
            raise ValueError('Join keys require TLS')
        self.world=World(join_key)
        self.tls=tls
        super().__init__((address,port),ActionHandler)

    def get_request(self):
        connection,address=super().get_request()
        if self.tls is not None:
            try:
                connection=self.tls.wrap_socket(connection,server_side=True,do_handshake_on_connect=False)
            except OSError:
                connection.close()
                raise
        return connection,address


class Client:
    def __init__(self,port,name,host='127.0.0.1',tls=None,join_key=None):
        if tls is None and host not in {'127.0.0.1','localhost'}:
            raise ValueError('Remote sessions require a trusted TLS certificate')
        if join_key is not None and tls is None:
            raise ValueError('Join keys require TLS')
        self.host,self.port,self.tls=host,port,tls
        self.seq=0
        self.token=self.send('join',name=name,join_key=join_key)['token']

    def send(self,action,**payload):
        request=dict(payload,action=action)
        if action!='join':
            request['token']=self.token
        with socket.create_connection((self.host,self.port),timeout=2.) as raw:
            conn=self.tls.wrap_socket(raw,server_hostname=self.host) if self.tls else raw
            with conn:
                conn.sendall(json.dumps(request,allow_nan=False).encode()+b'\n')
                with conn.makefile('rb') as messages:
                    response=json.loads(messages.readline(LIMIT+1))
        if 'error' in response:
            raise ValueError(response['error'])
        return response

    def move(self,dx,dz):
        self.seq+=1
        return self.send('input',move=[dx,dz],seq=self.seq)


def direction(dx,dz,deadzone=0.):
    magnitude=math.hypot(dx,dz)
    if magnitude<=deadzone:
        return 0.,0.
    strength=(min(magnitude,1.)-deadzone)/(1.-deadzone)
    return round(dx/magnitude*strength,4),round(dz/magnitude*strength,4)


class XInputState(ctypes.Structure):
    # XINPUT_STATE starts with a packet number followed by XINPUT_GAMEPAD.
    _fields_=[('packet',ctypes.c_uint32),('buttons',ctypes.c_uint16),
              ('left_trigger',ctypes.c_uint8),('right_trigger',ctypes.c_uint8),
              ('lx',ctypes.c_int16),('ly',ctypes.c_int16),
              ('rx',ctypes.c_int16),('ry',ctypes.c_int16)]


def controller_reader(slot):
    if sys.platform!='win32':
        raise ValueError('XInput controllers require Windows')
    for library in ('xinput1_4.dll','xinput9_1_0.dll'):
        try:
            get_state=ctypes.WinDLL(library,winmode=0x800).XInputGetState
            break
        except (OSError,AttributeError):
            continue
    else:
        raise ValueError('No system XInput library found')
    get_state.argtypes=(ctypes.c_uint32,ctypes.POINTER(XInputState))
    get_state.restype=ctypes.c_uint32
    snapshot=XInputState()

    def read():
        if get_state(slot,ctypes.byref(snapshot)):
            return None
        return direction(snapshot.lx/32768,-snapshot.ly/32768,.24)

    return read


class DeviceCapture:
    def __init__(self):
        self.origin=time.monotonic()
        self.events=[]

    def record(self,device,key,phase,position=(0,0,0),delta=(0,0,0)):
        stamp=round(time.monotonic()-self.origin,4)
        if len(self.events)<30000 and stamp<=600:
            self.events.append((stamp,device,key,phase,position,delta))

    def write(self,path):
        with path.open('x',encoding='utf8') as output:
            output.write('return function(offset)\n    local V=Vector3.new\n    offset=offset or 0\n')
            for at,device,key,phase,position,delta in self.events:
                pos=','.join(map(str,position))
                d=','.join(map(str,delta))
                output.write(f'    Stage:QueueInput(offset+{at}, Enum.UserInputType.{device}, '
                             f'Enum.KeyCode.{key}, Enum.UserInputState.{phase}, V({pos}), V({d}))\n')
            output.write('end\n')


def input_window(client,name,read_controller=None,slot=0,capture=None):
    root=tk.Tk()
    root.title(f'Voidcam Input - {name}')
    canvas=tk.Canvas(root,width=400,height=400,bg='#222b38')
    canvas.pack()
    hint=tk.StringVar(value='WASD, arrows or drag relative to the center. Keep this window focused.')
    tk.Label(root,textvariable=hint,padx=8,pady=8).pack()
    keys=set()
    mouse=None
    pointer_xy=(0,0,0)
    active=False
    previous_stick=None
    gamepad_kind=f'Gamepad{slot+1}'
    sent=(0,0)
    next_snapshot=0.
    size=400

    def update_direction(move):
        nonlocal sent
        if move!=sent:
            state=client.move(*move)
            sent=move
            return state

    def key(event,pressed):
        k=event.keysym
        if k in DIRECTIONS and (k in keys)!=pressed:
            keys.add(k) if pressed else keys.discard(k)
            if capture:
                capture.record('Keyboard',k.upper() if len(k)==1 else k,'Begin' if pressed else 'End')

    def pointer(event,phase):
        nonlocal mouse,pointer_xy
        position=(event.x,event.y,0)
        if capture:
            device='MouseMovement' if phase=='Change' else 'MouseButton1'
            delta=(position[0]-pointer_xy[0],position[1]-pointer_xy[1],0)
            capture.record(device,'None',phase,position,delta)
        pointer_xy=position
        if phase=='End':
            mouse=None
        else:
            canvas.focus_set()
            mouse=direction((event.x-size/2)/100,(event.y-size/2)/100,.1)

    def focus(_):
        nonlocal active
        active=True

    def blur(_):
        nonlocal active,mouse,previous_stick
        active=False
        if capture:
            for k in sorted(keys):
                capture.record('Keyboard',k.upper() if len(k)==1 else k,'Cancel')
            if mouse is not None:
                capture.record('MouseButton1','None','Cancel',pointer_xy)
            if previous_stick is not None:
                capture.record(gamepad_kind,'Thumbstick1','Cancel')
        mouse=None
        previous_stick=None
        keys.clear()
        try:
            update_direction((0,0))
        except (OSError,ValueError):
            pass

    def repaint():
        nonlocal next_snapshot,previous_stick
        try:
            gamepad=read_controller() if read_controller and active else None
            if gamepad!=previous_stick:
                if capture:
                    phase='End' if gamepad is None else 'Begin' if previous_stick is None else 'Change'
                    x,z=gamepad or (0,0)
                    px,pz=previous_stick or (0,0)
                    capture.record(gamepad_kind,'Thumbstick1',phase,(x,-z,0),(x-px,pz-z,0))
                previous_stick=gamepad
            if keys:
                dx=sum(DIRECTIONS[key][0] for key in keys)
                dz=sum(DIRECTIONS[key][1] for key in keys)
                requested=direction(dx,dz)
            else:
                requested=mouse or gamepad or (0,0)
            state=update_direction(requested)
            now=time.monotonic()
            if state is None and now>=next_snapshot:
                state=client.send('snapshot')
            if state is not None and now>=next_snapshot:
                next_snapshot=now+.07
                canvas.delete('all')
                canvas.create_oval(191,191,209,209,outline='#5d7089')
                for label,(x,z) in state['players'].items():
                    cx,cy=200+x*22,200+z*22
                    canvas.create_oval(cx-9,cy-9,cx+9,cy+9,fill='#ed9f61' if label==name else '#83abd1')
                    canvas.create_text(cx,cy-16,text=label,fill='white')
        except (OSError,ValueError) as error:
            hint.set(str(error))
        root.after(20,repaint)

    def close():
        blur(None)
        try:
            client.send('leave')
        except (OSError,ValueError):
            pass
        root.destroy()

    root.bind('<KeyPress>',lambda event:key(event,True))
    root.bind('<KeyRelease>',lambda event:key(event,False))
    root.bind('<FocusIn>',focus)
    root.bind('<FocusOut>',blur)
    canvas.bind('<ButtonPress-1>',lambda event:pointer(event,'Begin'))
    canvas.bind('<B1-Motion>',lambda event:pointer(event,'Change'))
    canvas.bind('<ButtonRelease-1>',lambda event:pointer(event,'End'))
    root.protocol('WM_DELETE_WINDOW',close)
    root.after(0,repaint)
    root.mainloop()


def write_capture(path, events):
    with path.open('x',encoding='utf8') as output:
        output.write('return {\n')
        for at,name,dx,dz,action in events:
            output.write(f'    {{{at},{json.dumps(name)},{dx},{dz},{json.dumps(action)}}},\n')
        output.write('}\n')


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('mode',choices=['host','client'])
    parser.add_argument('--port',type=int,default=49781)
    parser.add_argument('--listen',default='127.0.0.1',help='Host listen address (default local only)')
    parser.add_argument('--host',default='127.0.0.1',help='Client connection hostname')
    parser.add_argument('--certificate',type=Path,help='Host TLS certificate chain')
    parser.add_argument('--private-key',type=Path,help='Host TLS private key')
    parser.add_argument('--ca-file',type=Path,help='Client trust anchor for TLS')
    parser.add_argument('--join-key-file',type=Path,help='Shared join key in a local file')
    parser.add_argument('--name',default='Player')
    parser.add_argument('--record',type=Path,help='Write a Luau input log at host shutdown')
    parser.add_argument('--gamepad',type=int,choices=range(4),help='Read the left stick of a Windows XInput slot')
    parser.add_argument('--device-cues',type=Path,help='Save this client input as a Voidcam Luau module')
    args=parser.parse_args()
    try:
        join_key=None
        if args.join_key_file:
            join_key=args.join_key_file.read_text(encoding='ascii').strip()
            if not 24<=len(join_key)<=256 or not join_key.isprintable():
                raise ValueError('Join key must be 24 to 256 printable ASCII characters')
        if args.mode=='host':
            if args.record and args.record.exists():
                raise ValueError('The session capture already exists')
            if bool(args.certificate)!=bool(args.private_key):
                raise ValueError('Supply both the TLS certificate and private key')
            tls=None
            if args.certificate:
                tls=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
                tls.minimum_version=ssl.TLSVersion.TLSv1_2
                tls.load_cert_chain(args.certificate,args.private_key)
            relay=Relay(args.port,args.listen,tls,join_key)
        else:
            tls=ssl.create_default_context(cafile=args.ca_file) if args.ca_file else None
            if tls is not None:
                tls.minimum_version=ssl.TLSVersion.TLSv1_2
            read=controller_reader(args.gamepad) if args.gamepad is not None else None
            if args.device_cues and args.device_cues.exists():
                raise ValueError('The device cue file already exists')
            client=Client(args.port,args.name,args.host,tls,join_key)
    except (OSError,ValueError) as error:
        parser.error(str(error))
    if args.mode=='client':
        capture=DeviceCapture() if args.device_cues else None
        input_window(client,args.name,read,args.gamepad or 0,capture)
        if capture:
            capture.write(args.device_cues)
        return
    with relay as host:
        address,port=host.server_address
        print(f'Session listening on {address}:{port}',flush=True)
        try:
            host.serve_forever()
        except KeyboardInterrupt:
            pass
        finally:
            if args.record:
                with host.world.lock:
                    host.world.advance()
                    write_capture(args.record,host.world.events)


if __name__=='__main__':
    main()
