#!/usr/bin/env python3
"""Real managed listener acceptance. Requires a loopback-only network namespace.
Provide CLI + real Mihomo and optional preview-feature GUI; fixtures are only destinations."""
import argparse, contextlib, json, os, re, shutil, socket, socketserver, struct, subprocess, tempfile, time, threading
from pathlib import Path
from live_node_selection import Direct, Socks, serving, local_port, kept, check_exit, SELECTOR_HOST, LOOP

class BrowserPolicySocks(Socks):
 # Both managed test hosts may be selected, according to the attached revision.
 # The fixture still rejects any arbitrary host or port.
 allowed_hosts=(SELECTOR_HOST.encode(),b'ordinary.slyne.test')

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
def native_session(a, root, base_env, gui, profile, running, exercise, stopped, prove, domain_points=None, visit=None, when_running=None, clipboard=False):
 """Drive the production X11 window, not a snapshot scene. XTEST only targets our private X server."""
 import re, secrets
 root.mkdir(mode=0o700,exist_ok=True)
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
if sys.argv[1]=="write":
 x.XStringToKeysym.argtypes=[c.c_char_p];x.XStringToKeysym.restype=c.c_ulong
 x.XKeysymToKeycode.argtypes=[c.c_void_p,c.c_ulong];x.XKeysymToKeycode.restype=c.c_ubyte
 xt.XTestFakeKeyEvent.argtypes=[c.c_void_p,c.c_uint,c.c_int,c.c_ulong]
 for ch in sys.argv[2]:
  k=x.XKeysymToKeycode(p,x.XStringToKeysym(ch.encode()));assert k
  assert xt.XTestFakeKeyEvent(p,k,1,12);assert xt.XTestFakeKeyEvent(p,k,0,16)
else:
 assert xt.XTestFakeMotionEvent(p,-1,int(sys.argv[1]),int(sys.argv[2]),0);assert xt.XTestFakeButtonEvent(p,1,1,10);assert xt.XTestFakeButtonEvent(p,1,0,50)
x.XSync(p,0);x.XCloseDisplay(p)"""
  def send(*args):subprocess.run([os.sys.executable,'-c',click_code,*map(str,args)],env=env,check=True)
  def click(x,y):send(left+x,top+y)
  def capture(tag):
   if a.proof:
    a.proof.mkdir(parents=True,exist_ok=True)
    subprocess.run(['import','-window',wid,str(a.proof/(tag+'.png'))],check=True,env=env)
  time.sleep(.85)
  if visit is not None:
   assert (width,height)==(1024,680)
   def read_clipboard():
    # X11 selection is fetched from our private authenticated display only.
    script = 'import tkinter as tk; r=tk.Tk(); r.withdraw(); print(r.clipboard_get()); r.destroy()'
    data=subprocess.run([os.sys.executable,'-c',script],env=env,text=True,
     capture_output=True,timeout=5)
    return data.stdout.rstrip('\n') if data.returncode==0 else None
   visit(click,lambda text:send('write',text),capture,wait_until,*([read_clipboard] if clipboard else []))
   return
  if domain_points:
   # Coordinates come from the same build's measured 1024x680 accessibility
   # layout; the input and the data-plane checks below use the real X11 window.
   assert (width,height)==(1024,680)
   for p in domain_points[:-2]:
    click(*p);time.sleep(.45)
   start_point,stop_point=domain_points[-2:]
  else:raise AssertionError("provide coordinates measured from the same build")
  click(*start_point); running(); exercise(); time.sleep(.65)
  if when_running:
   when_running(click,lambda text:send('write',text),capture,wait_until)
  click(*stop_point);stopped()
  tag='native-x11-browser-policy' if len(domain_points)==4 else 'native-x11'
  prove(tag,{'visible_native_window':True,'width':width,'height':height,'input':'XTEST mouse in dedicated authenticated Xvfb','real_data_then_stopped':True,'machine_wide_capture':False})
  print(f'PASS: {tag}, OS mouse starts and stops the real core with verified data paths.')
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
  target=serving(stack,Direct,'DIRECT').server_address[1];up=serving(stack,BrowserPolicySocks,'UPSTREAM',target)
  profile.write_text(f'core = {json.dumps(str(engine))}\nport = {port}\nproxy_domains=[{json.dumps(SELECTOR_HOST)}]\n')
  def action(op,*args,body=None,ok=True,wait_for_start_lock=False):
   end=time.monotonic()+2
   while True:
    res=subprocess.run([cli,'--config',profile,'desktop',op,*args],text=True,input=json.dumps(body) if body is not None else None,capture_output=True,env=env,timeout=24)
    v=json.loads(res.stdout)
    # A read can observe the authenticated live port just before the initial
    # start request returns and releases its lock. Retry only that contention.
    if not (wait_for_start_lock and v.get('error')=='listener_operation_busy' and time.monotonic()<end):break
    time.sleep(.08)
   assert not res.stderr and v['ok']==ok and (res.returncode==0)==ok,(op,v,res.stderr)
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
  page=[{'t':.35,'key':'nav-rules'},{'t':.78,'key':'rules-domains'}]
  original_rules=[
   {'kind':'exact','domain':SELECTOR_HOST,'route':'proxy'},
   {'kind':'exact','domain':'ordinary.slyne.test','route':'direct'}
  ]
  browser_rev=action('browser-profile-save',body={'id':'docs','if_revision':None,'rules':original_rules})['profile']['revision']
  if gui:
   unconfigured=gui_run('no-source-before-start',page,2.5)
   assert 'Add a proxy source first' in unconfigured and 'browser-start-proxy' not in unconfigured
   source_page=gui_run('add-source-from-rules',page+[{'t':1.5,'key':'browser-add-source'}],2.5)
   assert 'sources-page' in source_page and listener()['state']=='stopped'
  y=root/'qa.yml';y.write_text(f'proxies:\n - {{name: Test exit, type: socks5, server: {LOOP}, port: {up.server_address[1]}, udp: false}}\n')
  def center(scene,key):
   e=next(e for e in json.loads(scene)['elements'] if e.get('key')==key and not e.get('inert'))
   x,y,w,h=e['rect']; return (round(x+w/2),round(y+h/2))
  def tap(t,key):return {'t':t,'key':key}
  def typing(t,text):return {'t':t,'type':'type','text':text}
  def saved():
   return {r['path'] for r in action('apps')['apps'] if r['selected']}
  probes=[]
  if gui:
   def close_process(p):
    if p.poll() is None:
     p.terminate()
     p.wait(4)
   for directory in ('Studio','studio'):
    app=root/directory/'QAEditor';app.parent.mkdir()
    shutil.copy2(shutil.which('sleep'),app)
    child=subprocess.Popen([app,'120'],env=env)
    stack.callback(close_process,child)
    probes.append((app,child))
   probe_paths={str(p) for p,_ in probes}
   discovered=action('apps')
   assert discovered.get('running_inventory')=='available'
   assert {row['path'] for row in discovered['apps'] if row['running']} >= probe_paths
   filter_app=[tap(.76,'app-search'),typing(1.05,'qaeditor')]
   landing=gui_run('split-first-run',filter_app,1.85)
   assert 'rules-page' in landing and 'nav-overview' not in landing
   assert 'Add a proxy source to start' in landing and 'App capture unavailable' in landing
   if a.xvfb:
    def first_window(click,write,capture,wait):
     click(*center(landing,'app-search'));write('qaeditor');time.sleep(.3)
     capture('native-first-run')
     click(*center(landing,'split-add-source'));time.sleep(.6)
     capture('native-first-source-form')
     assert not action('sources')['sources'] and not listener()['running']
    native_session(a,root/'first-x11',env,gui,profile,None,None,None,prove,visit=first_window)
   imported=gui_run('add-source-and-return-to-split',[
    tap(.85,'split-add-source'),tap(1.45,'source-label'),typing(1.66,'Acceptance'),
    tap(2.15,'source-file-add'),{'t':2.5,'type':'file-dialog','path':str(y)}],4.25)
   assert 'rules-page' in imported and 'Source saved.' in imported and 'Start local proxy' in imported
   src=action('sources')['sources'][0]
  else:
   src=action('source-import',body={'source_id':'lab','label':'Acceptance','source':str(y)})['sources'][0]
  action('node-select',body={'source_id':src['id'],'node_id':src['nodes'][0]['id']})
  if gui:
   split_idle=gui_run('app-first-options',filter_app,1.85)
   def route_key(scene,folder,choice):
    nodes=json.loads(scene)['elements']
    note=next(e for e in nodes if e.get('text')==f'Running · {folder}')
    prefix=re.search(r'^(.*?/app-[0-9a-f]{16})/',note['path']).group(1)+'/'
    return next(e['key'] for e in nodes if e['path'].startswith(prefix)
                and (e.get('key') or '').startswith('app-rule-'+choice+'-'))
   studio_key=route_key(split_idle,'Studio','add')
   lower_key=route_key(split_idle,'studio','add')
   assert studio_key!=lower_key
   if a.xvfb:
    def choose_both(click,write,capture,wait):
     click(*center(split_idle,'app-search'));write('qaeditor');time.sleep(.3)
     click(*center(split_idle,studio_key))
     wait(lambda:saved()=={str(probes[0][0])})
     time.sleep(.50)  # Allow the completed app readback to unlock the native controls.
     capture('native-first-app-rule')
     click(*center(split_idle,lower_key))
     wait(lambda:saved()==probe_paths)
     assert not listener()['running'] and action('status')['mode']=='unavailable'
     time.sleep(.22);capture('native-independent-app-rules')
     choices=gui_run('app-saved-actions-layout',filter_app,1.95)
     assert 'Not captured' in choices and 'Proxy rule' in choices
     remove_key=route_key(choices,'studio','remove')
     click(*center(choices,remove_key))
     wait(lambda:saved()=={str(probes[0][0])})
     time.sleep(.4);capture('native-rule-removed-only')
     click(*center(split_idle,lower_key))
     wait(lambda:saved()==probe_paths)
     close_process(probes[0][1])
     click(*center(split_idle,'refresh-apps'));time.sleep(.65)
     click(*center(split_idle,'filter-selected'));time.sleep(.25)
     capture('native-app-exited-rule-retained')
    native_session(a,root/'apps-x11',env,gui,profile,None,None,None,prove,visit=choose_both)
   else:
    chosen=gui_run('save-separate-apps',filter_app+[tap(1.6,studio_key),tap(2.3,lower_key)],3.35)
    assert 'App rule saved. Existing traffic unchanged.' in chosen and saved()==probe_paths
    close_process(probes[0][1])
   reloaded=gui_run('app-exited-rule-kept',filter_app+[tap(1.6,'filter-selected')],2.65)
   assert 'Not seen running · Studio' in reloaded and 'Running · studio' in reloaded
   both={r['path']:r for r in action('apps')['apps'] if r['path'] in probe_paths}
   assert both[str(probes[0][0])]['selected'] and not both[str(probes[0][0])]['running']
   assert both[str(probes[1][0])]['selected'] and both[str(probes[1][0])]['running']
   assert not action('status')['running'] and not listener()['running']
   prove('split-app-evidence',{'native_window_input':bool(a.xvfb),'real_processes_same_name_distinct_case_paths':True,
     'first_source_file_import_returns_to_split':True,'rules_saved_independently':True,'exit_observed_rule_retained':True,
     'capture':False,'loopback_auto_started':False,'actual_route_status_is_read_only':True,
     'removal_and_readd_verified_in_native_window':bool(a.xvfb)})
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
  def exercise(flipped=False):
   on=wait('running'); app=action('status')
   assert on['host']==LOOP and on['port']==port and not on['tun'] and not on['app_capture'] and not app['running'] and app['mode']=='unavailable'
   op='listener-start' if on.get('browser_profile') is None else 'listener-status'
   assert action(op,wait_for_start_lock=op=='listener-start')['local_listener']['session']==on['session']
   with contextlib.ExitStack() as flows:
    x=kept(flows,port,SELECTOR_HOST,target); z=kept(flows,port,'ordinary.slyne.test',target)
    labels=('DIRECT','UPSTREAM') if flipped else ('UPSTREAM','DIRECT')
    check_exit(x,'selected-domain',labels[0]);check_exit(z,'ordinary-domain',labels[1]);assert up.count()>0
    # A separately connected process/socket is not captured; diagnostics covers only the listener.
    with socket.create_connection((LOOP,target),timeout=3) as bypass:
     bypass.sendall(b'bypass\n');assert bypass.recv(64)==b'DIRECT:bypass\n'
    time.sleep(.3);diag=action('diagnostics')
    assert diag['live'] and diag['scope']=='relay_loopback' and diag['connection_count']>=2 and {x['route'] for x in diag['connections']} >= {'direct','upstream'},diag
    prove('updated-routes-and-scope' if flipped else 'routes-and-scope',{'listener_state':on['state'],'app_running':app['running'],'app_mode':app['mode'],'local_host':on['host'],'local_port':port,'browser_profile':on.get('browser_profile'),'real_connections':diag['connections'],'totals':diag['totals'],'explicit_payload_results':[*labels,'DIRECT (separate socket)']})
   return on
  if gui:
   split_on=gui_run('start-from-split',[{'t':.85,'key':'power'}],4.0,during=exercise);assert 'Stop local proxy' in split_on and 'Only explicitly connected apps' in split_on and 'App capture unavailable' in split_on,split_on[-1800:]
  else: action('listener-start');exercise()
  if gui:
   assert 'Not captured' in split_on and 'Local connections' in split_on
   connections=gui_run('split-go-to-observed-local-connections',
     [tap(.85,'split-local-connections')],2.4)
   assert 'activity-page' in connections and 'Local Slyne listener only' in connections
  old=listener()['session'];assert action('listener-stop','--if-session','0'*32,ok=False)['error']=='listener_session_changed';assert listener()['session']==old
  if gui:
   res=gui_run('stop-from-split',[{'t':.85,'key':'power'}],2.8);assert 'Start local proxy' in res and 'Stop local proxy' not in res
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
   active=gui_run('start-from-domain-rules',page+[{'t':1.72,'key':'browser-start-proxy'}],3.8)
   assert 'This version is loaded locally' in active and 'Profile actions' in active
   b=wait('running')
  else:b=action('listener-start','--browser-profile','docs','--if-profile-revision',browser_rev)['local_listener']
  assert b['browser_revision']==browser_rev;assert b['browser_profile']=='docs' and b['session']!=old
  assert action('listener-stop','--if-session',old,ok=False)['error']=='listener_session_changed'
  exercise();assert action('listener-start',ok=False)['error']=='stop_current_listener_before_switching_policy'
  updated=None
  if gui:
   # Retain a second real saved policy to prove its view cannot stop the active one.
   action('browser-profile-save',body={'id':'other','if_revision':None,'rules':[]})
   other=gui_run('another-policy-does-not-stop',page+[
    {'t':1.45,'key':'browser-choose'},{'t':1.80,'key':'browser-choice-other'}],2.95)
   assert 'Another browser profile is loaded' in other
   assert 'browser-stop-proxy' not in other and 'browser-start-proxy' not in other
   assert listener()['session']==b['session']
   changes=page+[
    {'t':1.45,'key':'browser-rule-0'},{'t':1.80,'key':'send-direct'},{'t':2.05,'key':'browser-rule-done'},
    {'t':2.45,'key':'browser-rule-1'},{'t':2.8,'key':'send-proxy'},{'t':3.05,'key':'browser-rule-done'}]
   draft=gui_run('unsaved-cannot-activate',changes,3.65)
   assert 'Saved version loaded; draft not applied' in draft and 'browser-start-proxy' not in draft
   changed=gui_run('saved-revision-pending',changes+[{'t':3.40,'key':'browser-save'}],4.65)
   assert 'An older version is still running' in changed and 'browser-start-proxy' not in changed,changed[-1600:]
   updated=next(v['revision'] for v in action('browser-profiles')['profiles'] if v['id']=='docs')
   assert updated!=browser_rev
   old_session=listener();assert old_session['session']==b['session'] and old_session['browser_revision']==browser_rev
   exercise() # Saving does not redirect either domain already using the local listener.
   assert action('listener-start','--browser-profile','docs','--if-profile-revision',updated,ok=False)['error']=='browser_profile_changed'
   off=gui_run('explicit-stop-older-rules',page+[{'t':1.65,'key':'browser-stop-proxy'}],3.2)
   assert 'Saved rules are not running' in off and not wait('stopped')['running']
   on=gui_run('start-saved-new-rules',page+[{'t':1.65,'key':'browser-start-proxy'}],3.7)
   current=wait('running')
   assert 'This version is loaded locally' in on and current['browser_revision']==updated
   assert current['session']!=b['session']
   assert action('listener-stop','--if-session',b['session'],ok=False)['error']=='listener_session_changed'
   exercise(flipped=True)
   # Refresh compares BOTH the current saved revision and the running one.
   def external_save():
    time.sleep(1.65)
    res=action('browser-profile-save',body={'id':'docs','rules':original_rules,'if_revision':updated})
    assert res['profile']['revision']==browser_rev
   read=gui_run('refresh-after-external-save',page+[{'t':2.55,'key':'browser-check-proxy'}],3.65,during=external_save)
   assert 'An older version is still running' in read and listener()['browser_revision']==updated
   # An external CLI stop is visible on an explicit UI read and not inferred
   # from a saved rule or any stale traffic counter.
   def external_stop():
    time.sleep(1.65)
    action('listener-stop','--if-session',current['session'])
   fresh=gui_run('refresh-after-external-stop',page+[{'t':2.55,'key':'browser-check-proxy'}],3.65,during=external_stop)
   assert 'Saved rules are not running' in fresh and not wait('stopped')['running']
   prove('browser-policy-revisions',{'different_loaded_revisions':True,'session_changed_only_on_explicit_restart':True,
    'draft_unapplied':True,'another_policy_cannot_stop':True,'external_save_readback':True,'external_stop_readback':True,
    'before':['UPSTREAM','DIRECT'],'after':['DIRECT','UPSTREAM']})
  else:
   action('listener-stop','--if-session',b['session']);assert wait('stopped')['state']=='stopped'
  assert action('listener-start','--browser-profile','absent',ok=False)['error']=='unknown_browser_profile'
  if a.xvfb:
   split_points=[center(split_idle,'power'),center(split_on,'power')]
   def inspect_live_split(click,write,capture,wait_window):
    session=listener()['session']
    assert not action('status')['running'] and action('status')['mode']=='unavailable'
    click(*center(split_on,'app-search'));write('qaeditor');time.sleep(.35)
    capture('native-local-proxy-on-app-not-captured')
    with contextlib.ExitStack() as flows:
     through=kept(flows,port,SELECTOR_HOST,target)
     direct=kept(flows,port,'ordinary.slyne.test',target)
     click(*center(split_on,'split-local-connections'))
     check_exit(through,'while-connections-page-open','UPSTREAM')
     check_exit(direct,'while-connections-page-open','DIRECT')
     def confirmed_routes():
      d=action('diagnostics')
      return d['live'] and d['scope']=='relay_loopback' and {r['route'] for r in d['connections']} >= {'upstream','direct'}
     wait_window(confirmed_routes)
     time.sleep(1.55)
     capture('native-scoped-local-connections')
    click(*center(split_on,'nav-rules'));time.sleep(.45)
    assert listener()['session']==session
    prove('native-split-live-scope',{'app_capture_unavailable':True,'process_declared_direct':False,
      'shortcut_to_scoped_connections':True,'distinct_live_listener_routes':['upstream','direct'],
      'listener_session_unchanged_when_inspecting':True})
   native_session(a,root,env,gui,profile,lambda:wait('running'),exercise,lambda:wait('stopped'),prove,
     split_points,when_running=inspect_live_split)
   idle=gui_run('domain-control-layout',page,2.05)
   points=[center(idle,'nav-rules'),center(idle,'rules-domains'),center(idle,'browser-start-proxy'),center(on,'browser-stop-proxy')]
   def verify_browser_window():
    status=exercise()
    assert status['browser_profile']=='docs' and status['browser_revision']==browser_rev
   native_session(a,root/'browser-x11',env,gui,profile,lambda:wait('running'),verify_browser_window,lambda:wait('stopped'),prove,points)
  print('PASS: real local start/stop, selected upstream vs direct, independent socket and port owner untouched, observed bytes, exact stale-stop rejection, scoped browser policy, no transparent capture.')
if __name__=='__main__': main()

