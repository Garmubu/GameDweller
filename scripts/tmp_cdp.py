"""Temporary: screenshots of the assistant through the WebView2 debugging port."""
import json
import sys
import time
import urllib.request

import websocket


def page_url():
    for _ in range(40):
        try:
            targets = json.load(urllib.request.urlopen("http://127.0.0.1:9222/json"))
            pages = [t for t in targets if t.get("type") == "page"]
            if pages:
                return pages[0]["webSocketDebuggerUrl"]
        except Exception as error:  # noqa: BLE001
            print("waiting for the debugging port:", error)
        time.sleep(2)
    sys.exit("no page")


ws = websocket.create_connection(page_url(), suppress_origin=True)
counter = 0


def call(method, **params):
    global counter
    counter += 1
    ws.send(json.dumps({"id": counter, "method": method, "params": params}))
    while True:
        message = json.loads(ws.recv())
        if message.get("id") == counter:
            return message.get("result", {})


def evaluate(expression):
    result = call("Runtime.evaluate", expression=expression, awaitPromise=True, returnByValue=True)
    return result.get("result", {}).get("value")


def shot(name):
    data = call("Page.captureScreenshot", format="jpeg", quality=75)["data"]
    print(f"SHOT-BEGIN {name}")
    for i in range(0, len(data), 4000):
        print(f"S64:{name}:" + data[i : i + 4000])
    print(f"SHOT-END {name}")


evaluate("localStorage.setItem('gamedweller.setupStep', '3'); location.reload(); true")
time.sleep(15)
shot("step")
print("TEXT step:", evaluate("document.body.innerText.slice(0, 2500)"))
evaluate(
    "[...document.querySelectorAll('button')].find(b => /Browse all sites/.test(b.textContent))?.click(); true"
)
time.sleep(4)
shot("catalog")
print("TEXT catalog:", evaluate("(document.querySelector('[role=dialog]') || document.body).innerText.slice(0, 2500)"))
time.sleep(40)
shot("catalog-later")
evaluate("document.querySelector('[role=dialog] .overflow-y-auto')?.scrollTo(0, 100000); true")
time.sleep(1)
shot("catalog-bottom")
