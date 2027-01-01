#!/usr/bin/env bash
# Actual HTTPS and SSH Git transport using synthetic loopback endpoints only.
# Run only in the isolated, disposable Ubuntu hosted job. Temporarily install
# a generated CA in that runner's OS trust and pin our generated SSH host key.
set -euo pipefail
: "${BIN:?exact slicevcs binary}" "${WORKROOT:?isolated scratch}"
test "${RUNNER_ENVIRONMENT:-}" = github-hosted
python3 - "$BIN" "$WORKROOT" <<'PY'
import base64, getpass, http.server, json, os, pathlib, pwd, re, shlex, shutil, socket, ssl, subprocess, sys, tempfile, threading, time, urllib.parse
binary, workroot = sys.argv[1:]
root = pathlib.Path(tempfile.mkdtemp(prefix="git-network-fixture-", dir=workroot)).resolve()
native = root/"native"; native.mkdir()
mirror = root/"mirror.git"; https_repo = root/"https.git"; ssh_repo = root/"ssh.git"
ref = "refs/heads/mirrored"
token = "SYNTHETIC_LOOPBACK_TOKEN_NOT_FOR_LOGS"
env = os.environ.copy()
env.update(JJ_USER="SliceVCS Network Fixture",JJ_EMAIL="fixture@example.invalid",JJ_CONFIG_DIR=str(root/"jj-config"),GIT_CONFIG_NOSYSTEM="1",GIT_CONFIG_GLOBAL="/dev/null",NO_PROXY="127.0.0.1",no_proxy="127.0.0.1")
for k in ("HTTP_PROXY","HTTPS_PROXY","ALL_PROXY","http_proxy","https_proxy","all_proxy"):
    env.pop(k,None)
pathlib.Path(env["JJ_CONFIG_DIR"]).mkdir()
def run(*a, cwd=None, check=True, e=None, timeout=40):
    return subprocess.run(list(map(str,a)),cwd=cwd,env=e or env,capture_output=True,check=check,timeout=timeout)
def cli(*a,check=True,e=None):
    return run(binary,*a,cwd=native,check=check,e=e)
def remote(*a,check=True,e=None):
    return cli("mirror","remote",*a,check=check,e=e)
def send(*a,e=None):
    q=remote("worker","--once","--timeout-secs","10",*a,e=e)
    assert token.encode() not in q.stdout+q.stderr
    return json.loads(q.stdout)
def git(repo,*a):
    return run("git","--git-dir",repo,*a)
def oid(repo,reference=ref):
    return git(repo,"rev-parse",reference).stdout.decode().strip()
def refs(repo):
    return set(git(repo,"for-each-ref","--format=%(refname)").stdout.decode().splitlines())
def publish(i,first=False):
    (native/"main.c").write_text(f"int main(void){{return {i};}}\n")
    cli("commit","-m",f"synthetic {i}")
    n=cli("log","-r","@-","--no-graph","-T","commit_id").stdout.decode()
    cli("bookmark","create" if first else "set","main","-r",n)
    assert json.loads(cli("mirror","worker","--once").stdout)["state"]=="synced"
    return oid(mirror,"refs/heads/main")
def assert_delivery(r,target,previous,repo):
    assert r["state"]=="delivered" and r["target"]==target and r["expected"]==previous and r["hook_verified"],r
    assert oid(repo)==target and refs(repo)=={ref}
    assert token not in (native/".jj/repo/git-mirror-remote-journal-v1.json").read_text()
    git(repo,"fsck","--full","--strict","--no-dangling")
def key(*a):
    run("ssh-keygen","-q","-t","ed25519","-N","",*a)
for repo in (https_repo,ssh_repo):
    run("git","init","--bare","--object-format=sha1","--template=",repo)
git(https_repo,"config","http.receivepack","true")
cli("init-slice");cli("mirror","configure",mirror,"--bookmark","main","--mode","full")
GA=publish(1,True)

# Root CA + independently signed IP-SAN server leaf. No verify-off changes.
ca=root/"ca.crt"; leaf=root/"leaf.crt"; certkey=root/"leaf.key"
run("openssl","req","-new","-x509","-nodes","-newkey","rsa:2048","-days","1","-subj","/CN=SliceVCS disposable fixture CA","-addext","basicConstraints=critical,CA:TRUE","-addext","keyUsage=critical,keyCertSign,cRLSign","-keyout",root/"ca.key","-out",ca)
run("openssl","req","-new","-nodes","-newkey","rsa:2048","-subj","/CN=127.0.0.1","-keyout",certkey,"-out",root/"leaf.csr")
(root/"leaf.ext").write_text("basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\nsubjectAltName=IP:127.0.0.1\n")
run("openssl","x509","-req","-in",root/"leaf.csr","-CA",ca,"-CAkey",root/"ca.key","-CAcreateserial","-days","1","-extfile",root/"leaf.ext","-out",leaf)
http_audit=[]; server_errors=[]
basic="Basic "+base64.b64encode(("fixture:"+token).encode()).decode()
class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self,*args): pass
    def do_GET(self): self.backend()
    def do_POST(self): self.backend()
    def backend(self):
        try:
            u=urllib.parse.urlsplit(self.path)
            allowed=u.path in ("/https.git/info/refs","/https.git/git-receive-pack","/https.git/git-upload-pack")
            if not allowed:
                self.send_error(404);return
            if self.headers.get("Authorization")!=basic:
                self.send_response(401);self.send_header("WWW-Authenticate",'Basic realm="fixture"');self.send_header("Content-Length","0");self.end_headers();return
            n=int(self.headers.get("Content-Length","0"))
            if n<0 or n>8*1024*1024 or self.headers.get("Transfer-Encoding"):self.send_error(413);return
            e=env.copy();e.update(GIT_PROJECT_ROOT=str(root),GIT_HTTP_EXPORT_ALL="1",PATH_INFO=u.path,QUERY_STRING=u.query,REQUEST_METHOD=self.command,REMOTE_USER="fixture",CONTENT_TYPE=self.headers.get("Content-Type",""),CONTENT_LENGTH=str(n))
            if self.headers.get("Git-Protocol"):e["HTTP_GIT_PROTOCOL"]=self.headers["Git-Protocol"]
            p=subprocess.run(["git","http-backend"],env=e,input=self.rfile.read(n),capture_output=True,check=True,timeout=15)
            header,body=p.stdout.split(b"\r\n\r\n",1);status=200;headers=[]
            for line in header.decode("ascii").split("\r\n"):
                k,v=line.split(":",1)
                if k.lower()=="status":status=int(v.strip().split()[0])
                elif k.lower()!="content-length":headers.append((k,v.strip()))
            self.send_response(status)
            for k,v in headers:self.send_header(k,v)
            self.send_header("Content-Length",str(len(body)));self.end_headers();self.wfile.write(body)
            http_audit.append((self.command,u.path,status))
        except Exception as ex:
            server_errors.append(type(ex).__name__)
            try:self.send_error(500)
            except OSError:pass
server=http.server.ThreadingHTTPServer(("127.0.0.1",0),Handler)
context=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER);context.load_cert_chain(leaf,certkey)
server.socket=context.wrap_socket(server.socket,server_side=True)
thread=threading.Thread(target=server.serve_forever,daemon=True);thread.start()
port=server.server_address[1];url=f"https://127.0.0.1:{port}/https.git"
helper=root/"credential-helper"; helper_audit=root/"helper-audit.jsonl"
helper.write_text("#!/usr/bin/env python3\nimport json,sys\nfrom pathlib import Path\nfields=dict(l.rstrip('\\n').split('=',1) for l in sys.stdin if '=' in l)\nif sys.argv[1]=='get':\n    assert fields.get('protocol')=='https' and fields.get('host')=="+repr(f"127.0.0.1:{port}")+" and fields.get('path')=='https.git'\n    with Path("+repr(str(helper_audit))+").open('a') as f: f.write(json.dumps({k:fields[k] for k in ('protocol','host','path')})+'\\n')\n    print('username=fixture\\npassword="+token+"')\n")
helper.chmod(0o700)
trust=pathlib.Path("/usr/local/share/ca-certificates")/("slicevcs-fixture-"+root.name+".crt")
installed=False; sshd=None; ssh_dir=None; known=None; known_original=None; known_mode=None; agent=None; ssh_env=None
try:
    p=json.loads(remote("configure","--url",url,"--ref",ref,"--credential-helper",helper).stdout);assert p["state"]=="configured"
    # Untrusted ephemeral CA must reject before authenticated receiver I/O.
    r=send();assert r["state"]!="delivered" and not refs(https_repo) and not http_audit,r
    assert not helper_audit.exists()
    run("sudo","install","-m","0644",ca,trust);installed=True
    run("sudo","update-ca-certificates",timeout=90)
    r=send("--retry");assert_delivery(r,GA,None,https_repo)
    assert helper_audit.exists() and ("POST","/https.git/git-receive-pack",200) in http_audit and not server_errors,server_errors
    assert git(https_repo,"show",ref+":main.c").stdout==b"int main(void){return 1;}\n"
    GB=publish(2);assert_delivery(send(),GB,GA,https_repo)
    assert git(https_repo,"show",ref+":main.c").stdout==b"int main(void){return 2;}\n"
    print("GIT_MIRROR_HTTPS_LOOPBACK_PASS",flush=True)

    # Separate loopback OpenSSH listener, ephemeral agent/client/host keys;
    # authorized_keys command restriction exposes only this disposable repo.
    user=pwd.getpwuid(os.getuid()).pw_name
    home=pathlib.Path(pwd.getpwuid(os.getuid()).pw_dir)
    ssh_dir=home/".ssh";ssh_dir.mkdir(mode=0o700,exist_ok=True)
    sd=pathlib.Path(tempfile.mkdtemp(prefix="slicevcs-ssh-fixture-",dir=ssh_dir))
    key("-f",sd/"host");key("-f",sd/"client")
    with socket.socket() as s:s.bind(("127.0.0.1",0));ssh_port=s.getsockname()[1]
    allowed=sd/"authorized_keys"; wrapper=sd/"only-git"
    upload="git-upload-pack '"+str(ssh_repo)+"'";receive="git-receive-pack '"+str(ssh_repo)+"'"
    wrapper.write_text("#!/bin/sh\ncase \"$SSH_ORIGINAL_COMMAND\" in\n"+shlex.quote(upload)+") exec "+shlex.quote(shutil.which("git-upload-pack"))+" "+shlex.quote(str(ssh_repo))+";;\n"+shlex.quote(receive)+") exec "+shlex.quote(shutil.which("git-receive-pack"))+" "+shlex.quote(str(ssh_repo))+";;\n*) exit 2;; esac\n")
    wrapper.chmod(0o700)
    allowed.write_text('restrict,command="'+str(wrapper)+'" '+(sd/"client.pub").read_text());allowed.chmod(0o600)
    config=sd/"sshd_config";config.write_text("\n".join([f"Port {ssh_port}","ListenAddress 127.0.0.1",f"HostKey {sd/'host'}",f"PidFile {sd/'pid'}",f"AuthorizedKeysFile {allowed}",f"AllowUsers {user}","PermitRootLogin no","PasswordAuthentication no","KbdInteractiveAuthentication no","PubkeyAuthentication yes","UsePAM yes","StrictModes yes","AllowTcpForwarding no","X11Forwarding no","PermitTunnel no","LogLevel ERROR",""]))
    run("sudo","mkdir","-p","/run/sshd")
    run("sudo","/usr/sbin/sshd","-t","-f",config)
    ssl_log=(sd/"sshd.log").open("wb");sshd=subprocess.Popen(["sudo","/usr/sbin/sshd","-D","-e","-f",str(config)],stdout=ssl_log,stderr=ssl_log,start_new_session=True)
    until=time.monotonic()+10
    while True:
        if sshd.poll() is not None:raise RuntimeError("loopback sshd did not start")
        try:
            with socket.create_connection(("127.0.0.1",ssh_port),timeout=.2):break
        except OSError:
            if time.monotonic()>until:raise
            time.sleep(.05)
    ssh_env=env.copy();agent=run("ssh-agent","-s").stdout.decode()
    for name in ("SSH_AUTH_SOCK","SSH_AGENT_PID"):
        ssh_env[name]=re.search(name+r"=([^;]+);",agent)[1]
    run("ssh-add",sd/"client",e=ssh_env)
    ssh_url=f"ssh://{user}@127.0.0.1:{ssh_port}{ssh_repo}"
    assert json.loads(remote("configure","--url",ssh_url,"--ref",ref,e=ssh_env).stdout)["state"]=="configured"
    known=ssh_dir/"known_hosts"
    if known.exists():
        assert not known.is_symlink()
        known_original=known.read_bytes();known_mode=known.stat().st_mode & 0o777
    host=f"[127.0.0.1]:{ssh_port}"
    # Never overwrite an existing trusted entry; isolated random endpoint.
    if known.exists():assert run("ssh-keygen","-F",host,"-f",known,check=False).returncode!=0
    r=send(e=ssh_env);assert r["state"]!="delivered" and not refs(ssh_repo),r
    host_key=" ".join((sd/"host.pub").read_text().split()[:2])
    with known.open("a") as f:
        if known_original and not known_original.endswith(b"\n"):f.write("\n")
        f.write(host+" "+host_key+"\n")
    known.chmod(0o600)
    no_agent=ssh_env.copy();no_agent.pop("SSH_AUTH_SOCK",None);no_agent.pop("SSH_AGENT_PID",None)
    r=send("--retry",e=no_agent);assert r["state"]!="delivered" and not refs(ssh_repo),r
    assert_delivery(send("--retry",e=ssh_env),GB,None,ssh_repo)
    GC=publish(3);assert_delivery(send(e=ssh_env),GC,GB,ssh_repo)
    assert git(ssh_repo,"show",ref+":main.c").stdout==b"int main(void){return 3;}\n"
    assert oid(https_repo)==GB
    print("GIT_MIRROR_SSH_LOOPBACK_PASS",flush=True)
finally:
    server.shutdown();server.server_close();thread.join(timeout=5)
    if ssh_env and agent:run("ssh-agent","-k",check=False,e=ssh_env)
    if sshd:
        # Only the fixture's own process group, no unrelated listener.
        run("sudo","kill","--","-"+str(sshd.pid),check=False)
        try:sshd.wait(timeout=5)
        except subprocess.TimeoutExpired:sshd.kill();sshd.wait(timeout=5)
    if known is not None:
        if known_original is None:known.unlink(missing_ok=True)
        else:known.write_bytes(known_original);known.chmod(known_mode)
    if 'sd' in locals():shutil.rmtree(sd,ignore_errors=True)
    if installed:
        run("sudo","rm","-f",trust)
        run("sudo","update-ca-certificates","--fresh",timeout=90)
PY
