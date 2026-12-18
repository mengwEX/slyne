#!/usr/bin/env python3
"""Real managed listener acceptance. Requires a loopback-only network namespace.
Provide CLI + real Mihomo and optional preview-feature GUI; fixtures are only destinations."""
import argparse, contextlib, json, os, socket, socketserver, struct, subprocess, tempfile, time, threading
from pathlib import Path
from live_node_selection import Direct, Socks, serving, local_port, kept, check_exit, SELECTOR_HOST, LOOP

class LabDNS(socketserver.BaseRequestHandler):
 # Two names, same 127.0.0.1; no forwarding and no external DNS dependency.
 def handle(self):
  data,sock=self.request
  i=12; labels=[]
  while data[i]:
   n=data[i]; assert 0 < n < 64; labels.append(data[i+1:i+1+n].decode()); i+=1+n
  q=data[12:i+5]; kind=struct.unpack_from('!H',data,i+1)[0]
  allowed='.'.join(labels).lower() in (SELECTOR_HOST,'ordinary.slyne.test')
  body=b''
  if allowed and kind==1:body=b'\xc0\x0c'+struct.pack('!HHIH',1,1,1,4)+socket.inet_aton(LOOP)
  sock.sendto(data[:2]+struct.pack('!HHHHH',0x8180 if allowed else 0x8183,1,int(bool(body)),0,0)+q+body,self.client_address)
def native_session(a, root, base_env, gui, profile, running, exercise, stopped, prove):
 """Drive the production X11 window, not a snapshot scene. XTEST only targets our private X server."""
 import ctypes as c, re, secrets
 assert not (os.environ.get('SLYNE_ALLOW_SYSTEM_X11')); display=next(n for n in range(320,431) if not Path(f'/tmp/.X{n}-lock').exists() and not Path(f'/tmp/.X11-unix/X{n}').exists())
 auth=root/'xauth';auth.touch(mode=0o600);xdg=root/'xdg-run';xdg.mkdir(mode=0o700)
 env={**base_env,'DISPLAY':f'127.0.0.1:{display}','XAUTHORITY':str(auth),'XDG_RUNTIME_DIR':str(xdg)}
 subprocess.run(['xauth','-f',auth,'add',env['DISPLAY'],'MIT-MAGIC-COOKIE-1',secrets.token_hex(16)],check=True,env=env,stdout=subprocess.DEVNULL)
 def wait_until(f,seconds=10):
  end=time.monotonic()+seconds
  while time.monotonic()<end:
   v=f()
   if v:return v
   time.sleep(.15)
  raise AssertionError('timed out waiting for the independent X11 display/window')
 def visible():
  res=subprocess.run(['xwininfo','-root','-tree'],env=env,capture_output=True,text=True)
  found=re.findall(r'(0x[0-9a-fA-F]+) "Slyne"',res.stdout)
  assert len(found)<=1;return found and found[0]
 def end(proc):
  if proc.poll() is None:
   proc.terminate()
   try:proc.wait(4)
   except subprocess.TimeoutExpired:proc.kill();proc.wait()
 with contextlib.ExitStack() as clean:
  x=clean.enter_context((root/'xserver.log').open('w+'))
  xp=subprocess.Popen([a.xvfb,f':{display}','-screen','0','1320x960x24','-nolisten','local','-nolisten','unix','-listen','tcp','-auth',auth],env=env,stdout=x,stderr=x);clean.callback(end,xp)
  try:wait_until(lambda:subprocess.run(['xdpyinfo'],env=env,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL).returncode==0)
  except AssertionError: x.seek(0);raise AssertionError('X server did not start: '+x.read()[-800:])
  gp=subprocess.Popen([gui,'--config',profile],env=env,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL);clean.callback(end,gp)
  wid=wait_until(visible); info=subprocess.check_output(['xwininfo','-id',wid],env=env,text=True)
  assert 'IsViewable' in info
  def number(field):return int(re.search(r'^\s*'+re.escape(field)+r':\s*(-?\d+)',info,re.M).group(1))
  width=number('Width');height=number('Height');left=number('Absolute upper-left X');top=number('Absolute upper-left Y')
  assert 950<=width<=1150 and height>=550
  # Never open the user's normal X server. The subprocess has only our display/cookie.
  click_code="""import ctypes as c,sys,os
x=c.CDLL('libX11.so.6');xt=c.CDLL('libXtst.so.6');x.XOpenDisplay.argtypes=[c.c_char_p];x.XOpenDisplay.restype=c.c_void_p
p=x.XOpenDisplay(os.environ['DISPLAY'].encode());assert p
x.XSync.argtypes=[c.c_void_p,c.c_int];x.XCloseDisplay.argtypes=[c.c_void_p]
xt.XTestFakeMotionEvent.argtypes=[c.c_void_p,c.c_int,c.c_int,c.c_int,c.c_ulong]
xt.XTestFakeButtonEvent.argtypes=[c.c_void_p,c.c_uint,c.c_int,c.c_ulong]
assert xt.XTestFakeMotionEvent(p,-1,int(sys.argv[1]),int(sys.argv[2]),0);assert xt.XTestFakeButtonEvent(p,1,1,10);assert xt.XTestFakeButtonEvent(p,1,0,50);x.XSync(p,0);x.XCloseDisplay(p)"""
  def click():subprocess.run([os.sys.executable,'-c',click_code,str(left+width-90),str(top+111)],env=env,check=True)
  time.sleep(.85); click(); running(); exercise(); time.sleep(.65);click();stopped()
  prove('native-x11',{'visible_native_window':True,'width':width,'height':height,'input':'XTEST mouse in dedicated authenticated Xvfb','real_data_then_stopped':True,'machine_wide_capture':False})
  print('PASS: actual native X11 window visible, OS mouse click starts and stops the real core while data and independent routes are observed.')

def main():
 a=argparse.ArgumentParser();a.add_argument('--cli',type=Path,required=True);a.add_argument('--engine',type=Path,required=True);a.add_argument('--gui',type=Path);a.add_argument('--proof',type=Path);a.add_argument('--xvfb',type=Path)
 a=a.parse_args(); cli=a.cli.resolve(strict=True); engine=a.engine.resolve(strict=True); gui=a.gui.resolve(strict=True) if a.gui else None
 assert {line.split(':')[0].strip() for line in Path('/proc/net/dev').read_text().splitlines()[2:]}=={'lo'}, 'requires a dedicated loopback-only namespace'
 assert socket.gethostbyname(SELECTOR_HOST)==LOOP and socket.gethostbyname('ordinary.slyne.test')==LOOP
 assert gui is None or cli.parent==gui.parent
 with tempfile.TemporaryDirectory(prefix='slyne-managed-') as tmp, contextlib.ExitStack() as stack:
  root=Path(tmp); home=root/'home';home.mkdir();profile=root/'relay.toml'; port=local_port()
  env={k:v for k,v in os.environ.items() if k in ('PATH','LD_LIBRARY_PATH','FONTCONFIG_PATH','DISPLAY','XAUTHORITY','XDG_RUNTIME_DIR','DBUS_SESSION_BUS_ADDRESS')}
  env.update(HOME=str(home),XDG_CONFIG_HOME=str(home),XDG_CACHE_HOME=str(home),TMPDIR=str(root),LANGUAGE='en_US',LANG='C.UTF-8',NO_PROXY=LOOP)
  dns=stack.enter_context(socketserver.UDPServer((LOOP,53),LabDNS)); threading.Thread(target=dns.serve_forever,kwargs={'poll_interval':.05},daemon=True).start();stack.callback(dns.shutdown)
  target=serving(stack,Direct,'DIRECT').server_address[1];up=serving(stack,Socks,'UPSTREAM',target)
  profile.write_text(f'core = {json.dumps(str(engine))}\nport = {port}\nproxy_domains=[{json.dumps(SELECTOR_HOST)}]\n')
  def action(op,*args,body=None,ok=True):
   res=subprocess.run([cli,'--config',profile,'desktop',op,*args],text=True,input=json.dumps(body) if body is not None else None,capture_output=True,env=env,timeout=24)
   v=json.loads(res.stdout);assert not res.stderr and v['ok']==ok and (res.returncode==0)==ok,(op,v,res.stderr)
   for field in ('BEGIN CERTIFICATE','bearer','socks5://',str(engine)):assert field not in res.stdout
   return v
  def listener():return action('listener-status')['local_listener']
  def prove(tag,selections):
   if a.proof:
    a.proof.mkdir(parents=True,exist_ok=True); (a.proof/(tag+'.json')).write_text(json.dumps(selections,indent=2)+'\n')
  def gui_run(tag,events,seconds,during=None):
   if not gui:return
   steps=root/(tag+'.steps.json');tree=root/(tag+'.tree.json');snap=root/(tag+'.png');steps.write_text(json.dumps(events))
   with subprocess.Popen([gui,'--config',profile,'--ui-test-companion','--realtime','--script',steps,'--tree',tree,'--snap',snap,'--at',str(seconds),'--theme','light','--scale','1','--prefer','reduce-motion'],env=env,stdout=subprocess.DEVNULL,stderr=subprocess.PIPE) as child:
    try:
     if during:during()
     _,err=child.communicate(timeout=seconds+14);assert child.returncode==0,err[-500:]
    finally:
     if child.poll() is None:child.kill();child.wait()
   out=tree.read_text()
   if a.proof:
    a.proof.mkdir(parents=True,exist_ok=True)
    (a.proof/(tag+'.tree.json')).write_text(out);(a.proof/(tag+'.png')).write_bytes(snap.read_bytes())
   return out
  y=root/'qa.yml';y.write_text(f'proxies:\n - {{name: Test exit, type: socks5, server: {LOOP}, port: {up.server_address[1]}, udp: false}}\n')
  src=action('source-import',body={'source_id':'lab','label':'Acceptance','source':str(y)})['sources'][0]
  action('node-select',body={'source_id':src['id'],'node_id':src['nodes'][0]['id']})
  browser_rev=action('browser-profile-save',body={'id':'docs','if_revision':None,'rules':[{'kind':'exact','domain':SELECTOR_HOST,'route':'proxy'}]})['profile']['revision']
  assert listener()['state']=='stopped'
  def cleanup():
   try:action('listener-stop')
   except Exception: pass
  stack.callback(cleanup)
  def wait(state):
   end=time.monotonic()+12
   while time.monotonic()<end:
    v=listener()
    if v['state']==state:return v
    time.sleep(.12)
   raise AssertionError(('timeout',state,v))
  def exercise():
   on=wait('running'); app=action('status')
   assert on['host']==LOOP and on['port']==port and not on['tun'] and not on['app_capture'] and not app['running'] and app['mode']=='unavailable'
   assert action('listener-start' if on.get('browser_profile') is None else 'listener-status')['local_listener']['session']==on['session']
   with contextlib.ExitStack() as flows:
    x=kept(flows,port,SELECTOR_HOST,target); z=kept(flows,port,'ordinary.slyne.test',target)
    check_exit(x,'selected-domain','UPSTREAM');check_exit(z,'ordinary-domain','DIRECT');assert up.count()>0
    # A separately connected process/socket is not captured; diagnostics covers only the listener.
    with socket.create_connection((LOOP,target),timeout=3) as bypass:
     bypass.sendall(b'bypass\n');assert bypass.recv(64)==b'DIRECT:bypass\n'
    time.sleep(.3);diag=action('diagnostics')
    assert diag['live'] and diag['scope']=='relay_loopback' and diag['connection_count']>=2 and {x['route'] for x in diag['connections']} >= {'direct','upstream'},diag
    prove('routes-and-scope',{'listener_state':on['state'],'app_running':app['running'],'app_mode':app['mode'],'local_host':on['host'],'local_port':port,'browser_profile':on.get('browser_profile'),'real_connections':diag['connections'],'totals':diag['totals'],'explicit_payload_results':['UPSTREAM','DIRECT','DIRECT (separate socket)']})
   return on
  if gui:
   res=gui_run('start-from-overview',[{'t':.85,'key':'power'}],4.0,during=exercise);assert 'Stop local proxy' in res and 'Only explicitly connected apps' in res and 'App capture unavailable' in res,res[-1800:]
  else: action('listener-start');exercise()
  old=listener()['session'];assert action('listener-stop','--if-session','0'*32,ok=False)['error']=='listener_session_changed';assert listener()['session']==old
  if gui:
   res=gui_run('stop-from-overview',[{'t':.85,'key':'power'}],2.8);assert 'Start local proxy' in res and 'Stop local proxy' not in res
  else:action('listener-stop','--if-session',old)
  assert wait('stopped')['running'] is False
  try:socket.create_connection((LOOP,port),timeout=1)
  except OSError:pass
  else:raise AssertionError('listener still bound after stop')
  # Normal independent listener on same port is never marked managed or killed, even when Start tries.
  with socket.socket() as stranger:
   stranger.bind((LOOP,port));stranger.listen()
   assert not listener()['running']
   assert action('listener-start',ok=False)['error']=='port_busy'
   assert not action('listener-stop')['local_listener']['running']
   with socket.create_connection((LOOP,port),timeout=2) as client:
    conn,_=stranger.accept();client.shutdown(socket.SHUT_WR);assert conn.recv(1)==b'';conn.close()
  assert action('listener-start','--browser-profile','docs','--if-profile-revision','0'*64,ok=False)['error']=='browser_profile_changed'
  if gui:
   gui_run('start-from-domain-rules',[{'t':.35,'key':'nav-rules'},{'t':.72,'key':'rules-domains'},{'t':1.12,'key':'browser-tools'},{'t':1.58,'key':'browser-start-proxy'}],3.5)
   b=wait('running')
  else:b=action('listener-start','--browser-profile','docs','--if-profile-revision',browser_rev)['local_listener']
  assert b['browser_revision']==browser_rev;assert b['browser_profile']=='docs' and b['session']!=old
  assert action('listener-stop','--if-session',old,ok=False)['error']=='listener_session_changed'
  exercise();assert action('listener-start',ok=False)['error']=='stop_current_listener_before_switching_policy'
  action('listener-stop','--if-session',b['session']);assert wait('stopped')['state']=='stopped'
  assert action('listener-start','--browser-profile','absent',ok=False)['error']=='unknown_browser_profile'
  if a.xvfb: native_session(a,root,env,gui,profile,lambda:wait('running'),exercise,lambda:wait('stopped'),prove)
  print('PASS: real local start/stop, selected upstream vs direct, independent socket and port owner untouched, observed bytes, exact stale-stop rejection, scoped browser policy, no transparent capture.')
if __name__=='__main__': main()

