"""Prepared paint SDK contracts; local transport doubles, no editor/GPU."""
import copy
import io
import json
import math
from pathlib import Path
import socket
import socketserver
import sys
import tempfile
import threading
import time
import unittest
from unittest.mock import patch

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parents[1]/"python"))
from texture_workshop import Client, PreparedRequestTimeout, WorkshopError
from reconstruction_stack_sdk import Peer


class PreparedSdk(unittest.TestCase):
    def test_projector_set_forwards_guarded_independent_draft(self):
        settings=dict(enabled=True,stencil=dict(image="a"*64,channel="alpha"),scale=[-0.5,0.75])
        with Peer(lambda method,params:dict(revision=7,tool_generation=12,projector=params["settings"])) as peer:
            result=peer.client.set_brush_projector(3,21,settings,expected_revision=7,expected_tool_generation=11)
            self.assertEqual(peer.requests[-1]["method"],"paint.projector.set")
            self.assertEqual(peer.requests[-1]["params"],dict(texture_set_id=3,layer_id=21,settings=settings,expected_revision=7,expected_tool_generation=11))
            self.assertEqual(result["projector"],settings)

    def test_summary_stroke_inspection_preserves_digest_page_and_old_default_wire(self):
        returned=dict(result_format="summary",strokes=[dict(index=2,evaluator_version=2,mode="paint",
            space="uv_stabilized",reference_resolution=[64,32],input_records=2,dab_records=47501,
            source_reprepare_available=True)],stroke_sha256=["a"*64],offset=2,total=3)
        with Peer(lambda method,params:returned) as peer:
            result=peer.client.paint_strokes(3,21,2,1,mask=True,summary_only=True)
            self.assertEqual(result,returned)
            self.assertEqual(peer.requests[-1]["params"],dict(texture_set_id=3,layer_id=21,offset=2,limit=1,mask=True,summary_only=True))
            peer.client.paint_strokes(3,21,offset=4,limit=5,summary_only=False)
            self.assertEqual(peer.requests[-1]["params"],dict(texture_set_id=3,layer_id=21,offset=4,limit=5,summary_only=False))
            peer.client.paint_strokes(3,21)
            self.assertEqual(peer.requests[-1]["params"],dict(texture_set_id=3,layer_id=21,offset=0,limit=16))
            peer.client.paint_strokes(3,21,2,7,mask=False,summary_only=None)
            self.assertEqual(peer.requests[-1]["params"],dict(texture_set_id=3,layer_id=21,offset=2,limit=7,mask=False))

    def test_mask_stroke_inspection_forwards_target_and_pagination_without_digest_recreation(self):
        returned=dict(strokes=[{"path":{"space":"uv_stabilized"}}],stroke_sha256=["a"*64],offset=2,total=3)
        with Peer(lambda method,params:returned) as peer:
            result=peer.client.paint_strokes(3,21,offset=2,limit=1,mask=True)
            self.assertEqual(peer.requests[-1]["method"],"paint.strokes")
            self.assertEqual(peer.requests[-1]["params"],dict(texture_set_id=3,layer_id=21,offset=2,limit=1,mask=True))
            self.assertEqual(result,returned)
            peer.client.paint_strokes(3,21,offset=4,limit=5,mask=False)
            self.assertEqual(peer.requests[-1]["params"],dict(texture_set_id=3,layer_id=21,offset=4,limit=5,mask=False))
            peer.client.paint_strokes(3,21)
            self.assertEqual(peer.requests[-1]["params"],dict(texture_set_id=3,layer_id=21,offset=0,limit=16))
            peer.client.paint_strokes(3,21,2,7)
            self.assertEqual(peer.requests[-1]["params"],dict(texture_set_id=3,layer_id=21,offset=2,limit=7))
            with self.assertRaises(TypeError): peer.client.paint_strokes(3,21,2,7,True)

    def test_cached_terminal_fallback_text_is_not_rpc_expiry(self):
        for state in ("error","cancelled","conflict"):
            c=self.client()
            with self.subTest(state=state),patch.object(c,"_call_with_timeout",return_value=self.status(
                    state,receipt_available=True,receipt_evicted=False,error="Editor did not answer in time")) as call:
                with self.assertRaises(WorkshopError) as caught:
                    c.wait_for_preparation("r",session_id="s",timeout=.02,poll_interval=0)
                self.assertEqual(caught.exception.code,state)
                self.assertEqual(str(caught.exception),"Editor did not answer in time")
                self.assertEqual(call.call_count,1)

    def test_same_text_with_unrelated_rpc_code_surfaces_immediately(self):
        c=self.client()
        with patch.object(c,"_call_with_timeout",side_effect=WorkshopError(
                "Editor did not answer in time","validation_error")) as call:
            with self.assertRaises(WorkshopError):
                c.wait_for_preparation("r",session_id="s",timeout=.02,poll_interval=0)
            self.assertEqual(call.call_count,1)

    def test_real_partial_response_cannot_extend_local_deadline(self):
        stopped=threading.Event(); requests=[]
        payload=json.dumps(dict(ok=True,result=self.status("complete",receipt_available=True,
            receipt_evicted=False,result=dict(revision=9)))).encode()+b"\n"
        class Handler(socketserver.StreamRequestHandler):
            def handle(self):
                requests.append(json.loads(self.rfile.readline()))
                # Every chunk arrives inside the old .08-second inactivity
                # timeout, but the whole line takes more than that budget.
                try:
                    for chunk in (payload[:10],payload[10:20],payload[20:30],payload[30:]):
                        if stopped.wait(.03): break
                        self.wfile.write(chunk); self.wfile.flush()
                except (BrokenPipeError,ConnectionResetError): pass
        with socketserver.TCPServer(("127.0.0.1",0),Handler) as server,tempfile.TemporaryDirectory() as directory:
            thread=threading.Thread(target=server.handle_request,daemon=True); thread.start()
            session=Path(directory)/"session.json"
            session.write_text(json.dumps(dict(api_version=1,address=f"127.0.0.1:{server.server_address[1]}",token="test-only")))
            c=Client(session); started=time.monotonic()
            try:
                with self.assertRaises(PreparedRequestTimeout) as caught:
                    c.wait_for_preparation("r",session_id="s",timeout=.08,poll_interval=0)
                self.assertEqual((caught.exception.session_id,caught.exception.target_request_id),("s","r"))
                self.assertLess(time.monotonic()-started,.25)
                self.assertEqual([r["method"] for r in requests],["paint.preparation.status"])
            finally:
                stopped.set(); thread.join(timeout=1)
                self.assertFalse(thread.is_alive())

    def test_cumulative_connect_send_read_budget_is_one_deadline(self):
        class Clock:
            value=0
            def monotonic(self): return self.value
        clock=Clock(); allowances=[]
        payload=b'{"ok":true,"result":{"revision":9}}\n'
        class Stream:
            def __enter__(self): return self
            def __exit__(self,*args): pass
            def settimeout(self,value): allowances.append(value)
            def sendall(self,data): clock.value+=.035
            def recv(self,size): clock.value+=.035; return payload
            def makefile(self,*args):
                clock.value+=.035
                return io.BytesIO(payload)
        def connect(address,timeout):
            allowances.append(timeout); clock.value+=.04; return Stream()
        with tempfile.TemporaryDirectory() as directory:
            session=Path(directory)/"session.json"
            session.write_text(json.dumps(dict(api_version=1,address="127.0.0.1:1",token="test-only")))
            c=Client(session)
            with patch("texture_workshop.client.time.monotonic",clock.monotonic),patch(
                    "texture_workshop.client.socket.create_connection",connect):
                with self.assertRaises(TimeoutError):
                    c._call_with_timeout("test",{},.1)
            self.assertAlmostEqual(allowances[0],.1)
            self.assertTrue(any(math.isclose(a,.06,abs_tol=1e-9) for a in allowances))
            self.assertTrue(any(math.isclose(a,.025,abs_tol=1e-9) for a in allowances))

    def test_raw_forwarding_requires_revision_and_identity_without_project_read(self):
        raw={"settings":{"distance":2},"input":{"space":"uv","points":[]}}
        original=copy.deepcopy(raw)
        with Peer() as peer:
            peer.client.paint_stabilized_stroke(3,21,raw,expected_revision=8,
                session_id="session",request_id="raw",mask=True,replace_index=2,
                replace_stroke_sha256="a"*64)
            self.assertEqual(len(peer.requests),1)
            self.assertEqual(peer.requests[0]["method"],"paint.stabilized_stroke")
            self.assertEqual(peer.requests[0]["params"],dict(texture_set_id=3,layer_id=21,
                request=original,expected_revision=8,session_id="session",request_id="raw",
                mask=True,replace_index=2,replace_stroke_sha256="a"*64))
            with self.assertRaises(TypeError): peer.client.paint_stabilized_stroke(3,21,raw)
        self.assertEqual(raw,original)

    def test_status_cancel_distinguish_target_identity(self):
        with Peer() as peer:
            peer.client.preparation_status("raw",session_id="session")
            self.assertEqual(peer.requests[-1]["params"],dict(session_id="session",target_request_id="raw"))
            peer.client.cancel_preparation("raw",session_id="session",expected_revision=8,request_id="cancel")
            self.assertEqual(peer.requests[-1]["method"],"paint.preparation.cancel")
            self.assertEqual(peer.requests[-1]["params"],dict(session_id="session",target_request_id="raw",
                                                            expected_revision=8,request_id="cancel"))

    def test_prepared_file_preserves_caller_checksum_and_old_wire(self):
        with Peer() as peer:
            peer.client.paint_stroke_file(3,21,"old.json",expected_revision=8)
            self.assertEqual(peer.requests[-1]["params"],dict(texture_set_id=3,layer_id=21,
                path="old.json",mask=False,expected_revision=8))
            peer.client.paint_stroke_file(3,21,"resolved.json",prepare=True,stroke_sha256="b"*64,
                expected_revision=8,session_id="session",request_id="file")
            self.assertEqual(peer.requests[-1]["params"],dict(texture_set_id=3,layer_id=21,
                path="resolved.json",mask=False,prepare=True,stroke_sha256="b"*64,
                expected_revision=8,session_id="session",request_id="file"))
            for kwargs in [dict(prepare=True),dict(prepare=True,stroke_sha256="b"*64),
                           dict(prepare=True,stroke_sha256="b"*64,expected_revision=8)]:
                with self.assertRaises(ValueError): peer.client.paint_stroke_file(3,21,"x",**kwargs)

    def status(self,state,**fields):
        return dict(state=state,session_id="s",target_request_id="r",**fields)

    def client(self): return Client("unused-session.json")

    def test_wait_does_not_treat_committed_retiring_as_terminal(self):
        c=self.client()
        values=[self.status("preparing"),self.status("retiring",committed_revision=9),
                self.status("complete",receipt_available=True,receipt_evicted=False,result={"revision":9,"no_hit":False})]
        with patch.object(c,"_call_with_timeout",side_effect=values) as call:
            self.assertEqual(c.wait_for_preparation("r",session_id="s",poll_interval=0),{"revision":9,"no_hit":False})
            self.assertEqual(call.call_count,3)
            self.assertTrue(all(x.args[0]=="paint.preparation.status" for x in call.call_args_list))

    def test_local_timeout_carries_identity_and_last_status_without_cancel(self):
        c=self.client(); status=self.status("retiring",cancel_requested=True)
        with patch.object(c,"_call_with_timeout",return_value=status) as call:
            with self.assertRaises(PreparedRequestTimeout) as caught:
                c.wait_for_preparation("r",session_id="s",timeout=.005,poll_interval=.01)
            error=caught.exception
            self.assertEqual((error.session_id,error.target_request_id,error.last_status),("s","r",status))
            self.assertTrue(all(x.args[0]=="paint.preparation.status" for x in call.call_args_list))
            self.assertTrue(all(0<x.args[2]<=.005 for x in call.call_args_list))

    def test_terminal_errors_include_cancel_deadline_and_conflict(self):
        for state in ("error","cancelled","conflict"):
            c=self.client()
            with self.subTest(state=state),patch.object(c,"_call_with_timeout",return_value=self.status(
                    state,receipt_available=True,receipt_evicted=False,error="deadline or captured failure")):
                with self.assertRaisesRegex(WorkshopError,"deadline or captured failure"):
                    c.wait_for_preparation("r",session_id="s")

    def test_evicted_receipt_never_replays(self):
        c=self.client()
        with patch.object(c,"_call_with_timeout",return_value=self.status("complete",
                receipt_available=False,receipt_evicted=True)) as call:
            with self.assertRaisesRegex(WorkshopError,"evicted"):
                c.wait_for_preparation("r",session_id="s")
            self.assertEqual(call.call_count,1)

    def test_unknown_receipt_can_retry_only_identical_original_parameters(self):
        c=self.client(); params=dict(session_id="s",request_id="r",expected_revision=8,request={"strict":"payload"})
        original=copy.deepcopy(params)
        with patch.object(c,"_call_with_timeout",side_effect=[self.status("unknown",receipt_available=False,
                receipt_evicted=False),{"revision":9,"no_hit":True}]) as call:
            self.assertEqual(c.wait_for_preparation("r",session_id="s",original_method="paint.stabilized_stroke",
                original_parameters=params),{"revision":9,"no_hit":True})
            self.assertEqual(call.call_args_list[1].args[:2],("paint.stabilized_stroke",original))
        self.assertEqual(params,original)

    def test_unknown_without_original_fails_without_creating_identity(self):
        c=self.client()
        with patch.object(c,"_call_with_timeout",return_value=self.status("unknown")) as call:
            with self.assertRaisesRegex(WorkshopError,"unknown"):
                c.wait_for_preparation("r",session_id="s")
            self.assertEqual(call.call_count,1)

    def test_invalid_recovery_identity_rejects_before_transport(self):
        c=self.client()
        with patch.object(c,"_call_with_timeout") as call:
            with self.assertRaises(ValueError):
                c.wait_for_preparation("r",session_id="s",original_method="paint.stabilized_stroke",
                    original_parameters=dict(session_id="s",request_id="different",expected_revision=8))
            call.assert_not_called()

    def test_transport_timeout_does_not_cancel_or_invent_new_identity(self):
        c=self.client()
        with patch.object(c,"_call_with_timeout",side_effect=[TimeoutError(),self.status("complete",
                receipt_available=True,receipt_evicted=False,result={"revision":9})]) as call:
            self.assertEqual(c.wait_for_preparation("r",session_id="s",poll_interval=0),{"revision":9})
            self.assertEqual(call.call_count,2)

    def test_recoverable_rpc_expiry_is_distinct_from_other_command_errors(self):
        for error in (WorkshopError("Preparation RPC deadline exceeded; recover using the same request identity","timeout"),
                      WorkshopError("Editor did not answer in time","command_error")):
            c=self.client()
            with patch.object(c,"_call_with_timeout",side_effect=[error,self.status("complete",
                    receipt_available=True,receipt_evicted=False,result={"revision":9})]):
                self.assertEqual(c.wait_for_preparation("r",session_id="s",poll_interval=0),{"revision":9})
        c=self.client()
        with patch.object(c,"_call_with_timeout",side_effect=WorkshopError("Invalid target","command_error")) as call:
            with self.assertRaisesRegex(WorkshopError,"Invalid target"):
                c.wait_for_preparation("r",session_id="s")
            self.assertEqual(call.call_count,1)

    def test_no_hit_result_is_preserved_and_status_identity_is_checked(self):
        c=self.client(); result=dict(revision=8,stroke_count=0,no_hit=True,generated_in_this_session=True)
        with patch.object(c,"_call_with_timeout",return_value=self.status("complete",receipt_available=True,
                receipt_evicted=False,result=result)):
            self.assertEqual(c.wait_for_preparation("r",session_id="s"),result)
        with patch.object(c,"_call_with_timeout",return_value=dict(state="complete",session_id="other",target_request_id="r")):
            with self.assertRaisesRegex(WorkshopError,"identity"):
                c.wait_for_preparation("r",session_id="s")

    def test_public_call_retains_15_second_timeout_and_timeout_wire_parameter(self):
        c=self.client()
        with patch.object(c,"_call_transport",return_value={}) as call:
            c.call("test",timeout=3)
            call.assert_called_once_with("test",{"timeout":3},15)
        with Peer() as peer,patch("texture_workshop.client.socket.create_connection",wraps=socket.create_connection) as connect:
            peer.client.call("test",timeout=3)
            self.assertEqual(peer.requests[-1]["params"],{"timeout":3})
            self.assertEqual(connect.call_args.kwargs["timeout"],15)


if __name__=="__main__": unittest.main(verbosity=2)
