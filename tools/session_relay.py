"""Loopback player replication and keyboard capture for local Voidcam rehearsals."""
import argparse
import json
import math
from pathlib import Path
import secrets
import socket
import socketserver
import threading
import time
import tkinter as tk

LIMIT = 4096
MAX_PLAYERS = 16
DIRECTIONS = {'a':(-1,0),'d':(1,0),'w':(0,-1),'s':(0,1),
              'Left':(-1,0),'Right':(1,0),'Up':(0,-1),'Down':(0,1)}


class World:
    def __init__(self):
        self.players = {}
        self.lock = threading.Lock()
        self.last = time.monotonic()
        self.events = []
        self.origin = self.last

    def advance(self):
        now = time.monotonic()
        dt = now-self.last
        self.last = now
        for player in self.players.values():
            x,z=player['position']
            dx,dz=player['move']
            player['position']=[round(max(-8,min(8,x+4*dx*dt)),6),
                                round(max(-8,min(8,z+4*dz*dt)),6)]

    def record(self, player, direction, action):
        if len(self.events) < 30000:
            self.events.append([round(self.last-self.origin,4), player['name'], *direction,action])

    def request(self, msg):
        with self.lock:
            self.advance()
            op=msg.get('action')
            if op=='join':
                name=msg.get('name')
                if not isinstance(name,str) or not name.isascii() or not name.replace('_','').isalnum() or len(name)>20:
                    raise ValueError('Use a player name of up to 20 letters, digits or underscores')
                if len(self.players)>=MAX_PLAYERS or any(p['name']==name for p in self.players.values()):
                    raise ValueError('No free slot with that name')
                token=secrets.token_urlsafe(16)
                self.players[token]={'name':name,'position':[0.,0.],'move':[0.,0.],'seq':0}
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
            return {'ack':player['seq'],'players':{
                p['name']:p['position'] for p in self.players.values()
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
        except TimeoutError:
            return
        try:
            self.wfile.write(json.dumps(result,allow_nan=False).encode()+b'\n')
        except OSError:
            return


class Relay(socketserver.ThreadingTCPServer):
    daemon_threads=True

    def __init__(self,port=0):
        self.world=World()
        super().__init__(('127.0.0.1',port),ActionHandler)


class Client:
    def __init__(self,port,name):
        self.port=port
        self.seq=0
        self.token=self.send('join',name=name)['token']

    def send(self,action,**payload):
        request=dict(payload,action=action)
        if action!='join':
            request['token']=self.token
        with socket.create_connection(('127.0.0.1',self.port),timeout=2.) as conn:
            conn.sendall(json.dumps(request,allow_nan=False).encode()+b'\n')
            with conn.makefile('rb') as messages:
                response=json.loads(messages.readline(LIMIT+1))
        if 'error' in response:
            raise ValueError(response['error'])
        return response

    def move(self,dx,dz):
        self.seq+=1
        return self.send('input',move=[dx,dz],seq=self.seq)


def keyboard_window(client,name):
    root=tk.Tk()
    root.title(f'Voidcam Input - {name}')
    canvas=tk.Canvas(root,width=400,height=400,bg='#222b38')
    canvas.pack()
    hint=tk.StringVar(value='Use WASD or arrow keys while this window has focus')
    tk.Label(root,textvariable=hint,padx=8,pady=8).pack()
    keys=set()

    def update_direction():
        dx=sum(DIRECTIONS[key][0] for key in keys)
        dz=sum(DIRECTIONS[key][1] for key in keys)
        client.move(max(-1,min(1,dx)),max(-1,min(1,dz)))

    def key(event,pressed):
        k=event.keysym
        if k not in DIRECTIONS or (k in keys)==pressed:
            return
        keys.add(k) if pressed else keys.discard(k)
        try:
            update_direction()
        except (OSError, ValueError) as error:
            hint.set(str(error))

    def blur(_):
        if keys:
            keys.clear()
            try:
                update_direction()
            except (OSError,ValueError):
                pass

    def repaint():
        try:
            state=client.send('snapshot')
            canvas.delete('all')
            for label,(x,z) in state['players'].items():
                cx,cy=200+x*22,200+z*22
                canvas.create_oval(cx-9,cy-9,cx+9,cy+9,fill='#ed9f61' if label==name else '#83abd1')
                canvas.create_text(cx,cy-16,text=label,fill='white')
        except (OSError,ValueError) as error:
            hint.set(str(error))
        root.after(70,repaint)

    def close():
        try:
            client.send('leave')
        except (OSError,ValueError):
            pass
        root.destroy()

    root.bind('<KeyPress>',lambda event:key(event,True))
    root.bind('<KeyRelease>',lambda event:key(event,False))
    root.bind('<FocusOut>',blur)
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
    parser.add_argument('--name',default='Player')
    parser.add_argument('--record',type=Path,help='Write a Luau input log at host shutdown')
    args=parser.parse_args()
    if args.mode=='client':
        keyboard_window(Client(args.port,args.name),args.name)
        return
    with Relay(args.port) as host:
        print(f'Session listening on 127.0.0.1:{host.server_address[1]}',flush=True)
        try:
            host.serve_forever()
        except KeyboardInterrupt:
            pass
        finally:
            if args.record:
                with host.world.lock:
                    write_capture(args.record,host.world.events)


if __name__=='__main__':
    main()
