"""A fake operator vault speaking ftll-secret-helper/1, for tests only.

fake-vault.py --dir DIR --me COMMANDER VERB

DIR/values/<name>     the secrets (fake ones)
DIR/authorised/<id>   commanders allowed in; remove one to revoke it
DIR/locked            present: the vault is locked
DIR/hang              present: never answer
"""
import json, os, sys, time

args = sys.argv[1:]
verb = args[-1]
vault = args[args.index("--dir") + 1]
me = args[args.index("--me") + 1]
request = json.loads(sys.stdin.read() or "{}")
assert request.get("protocol") == 1

if os.path.exists(os.path.join(vault, "hang")):
    time.sleep(3600)
if os.path.exists(os.path.join(vault, "locked")):
    print("fake vault is locked: run fake-unlock", file=sys.stderr)
    sys.exit(3)
if not os.path.exists(os.path.join(vault, "authorised", me)):
    print(f"commander {me} isn't authorised: run fake-authorise {me}", file=sys.stderr)
    sys.exit(4)
if verb == "status":
    sys.exit(0)

path = os.path.join(vault, "values", request["name"].replace("/", "%2F"))
exists = os.path.exists(path)
if verb == "get":
    if not exists:
        sys.exit(2)
    print(json.dumps({"value": open(path).read()}))
elif verb in ("put", "rotate"):
    if verb == "put" and exists:
        sys.exit(5)
    if verb == "rotate" and not exists:
        sys.exit(2)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as out:
        out.write(request["value"])
elif verb == "erase":
    if exists:
        os.remove(path)
else:
    print(f"unknown verb {verb}", file=sys.stderr)
    sys.exit(1)
