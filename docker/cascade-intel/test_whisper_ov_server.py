"""NPU 版 Whisper 服務的契約測試：模型以函式注入，不需要 NPU。

執行：PYTHONPATH=docker/cascade-intel:scripts python3 -m unittest docker/cascade-intel/test_whisper_ov_server.py
（需要 fastapi、httpx、python-multipart、av、numpy、opencc）
"""

import io
import threading
import time
import unittest
import wave
from types import SimpleNamespace

import numpy as np
from fastapi.testclient import TestClient
from whisper_ov_server import (
    create_app,
    decode_audio,
    is_speech,
    load_short_model,
    make_short_transcriber,
    make_transcriber,
    speech_only,
    voiced_seconds,
)


def wav_bytes(samples, rate=16000):
    pcm = (np.clip(samples, -1, 1) * 32767).astype("<i2")
    buf = io.BytesIO()
    with wave.open(buf, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(rate)
        w.writeframes(pcm.tobytes())
    return buf.getvalue()


def tone(seconds=2.0, rate=16000, amp=0.3):
    t = np.arange(int(seconds * rate)) / rate
    return (amp * np.sin(2 * np.pi * 220 * t)).astype(np.float32)


def post(client, audio, **form):
    return client.post(
        "/v1/audio/transcriptions", files={"file": ("a.wav", audio, "audio/wav")}, data=form
    )


class TranscriptionContractTest(unittest.TestCase):
    def test_returns_text_json_and_passes_audio_and_language_to_the_model(self):
        seen = {}

        def transcribe(samples, language):
            seen["n"] = len(samples)
            seen["language"] = language
            return "你好"

        with TestClient(create_app(transcribe)) as client:
            response = post(client, wav_bytes(tone(2.0)), language="zh", model="whisper-small")
        self.assertEqual(response.status_code, 200)
        self.assertEqual(response.json(), {"text": "你好"})
        self.assertEqual(seen["n"], 32000)
        self.assertEqual(seen["language"], "zh")

    def test_chinese_output_is_traditional_and_credits_are_removed(self):
        with TestClient(create_app(lambda s, lang: "你觉得民主制度怎么样 字幕by某某")) as client:
            text = post(client, wav_bytes(tone()), language="zh").json()["text"]
        self.assertEqual(text, "你覺得民主制度怎麼樣")

    def test_missing_language_lets_the_model_detect(self):
        seen = {}

        def transcribe(samples, language):
            seen["language"] = language
            return "x"

        with TestClient(create_app(transcribe)) as client:
            post(client, wav_bytes(tone()))
        self.assertIsNone(seen["language"])

    def test_silence_returns_empty_text_without_calling_the_model(self):
        def transcribe(samples, language):
            raise AssertionError("model must not run on silence")

        with TestClient(create_app(transcribe)) as client:
            quiet = post(client, wav_bytes(np.zeros(32000, dtype=np.float32)), language="zh")
            faint = post(client, wav_bytes(tone(amp=0.0005)), language="zh")
        self.assertEqual(quiet.json(), {"text": ""})
        self.assertEqual(faint.json(), {"text": ""})

    def test_very_short_audio_returns_empty_text_without_calling_the_model(self):
        def transcribe(samples, language):
            raise AssertionError("model must not run on clicks")

        with TestClient(create_app(transcribe)) as client:
            response = post(client, wav_bytes(tone(0.1)), language="zh")
        self.assertEqual(response.json(), {"text": ""})

    def test_audio_without_speech_according_to_vad_never_reaches_the_model(self):
        def transcribe(samples, language):
            raise AssertionError("model must not run when VAD finds no speech")

        with TestClient(create_app(transcribe, vad=lambda s: s[:0])) as client:
            response = post(client, wav_bytes(tone()), language="zh")
        self.assertEqual(response.json(), {"text": ""})

    def test_model_only_receives_the_speech_part_chosen_by_vad(self):
        seen = {}

        def transcribe(samples, language):
            seen["n"] = len(samples)
            return "好"

        with TestClient(create_app(transcribe, vad=lambda s: s[:16000])) as client:
            post(client, wav_bytes(tone(3.0)), language="zh")
        self.assertEqual(seen["n"], 16000)

    def test_prompt_echo_is_dropped(self):
        prompt = "蘇格拉底、產婆術、反詰法"
        with TestClient(create_app(lambda s, lang: "蘇格拉底、產婆術、反詰法")) as client:
            response = post(client, wav_bytes(tone()), language="zh", prompt=prompt)
        self.assertEqual(response.json(), {"text": ""})

    def test_model_failure_does_not_expose_internal_errors(self):
        def transcribe(samples, language):
            raise RuntimeError("secret NPU driver path /opt/x")

        with TestClient(create_app(transcribe), raise_server_exceptions=False) as client:
            response = post(client, wav_bytes(tone()), language="zh")
        self.assertEqual(response.status_code, 500)
        self.assertNotIn("secret", response.text)

    def test_undecodable_upload_is_a_client_error(self):
        with TestClient(create_app(lambda s, lang: "x")) as client:
            response = post(client, b"not audio at all", language="zh")
        self.assertEqual(response.status_code, 400)

    def test_requests_run_one_at_a_time_because_the_npu_pipeline_is_single_stream(self):
        active = {"now": 0, "max": 0}
        guard = threading.Lock()

        def transcribe(samples, language):
            with guard:
                active["now"] += 1
                active["max"] = max(active["max"], active["now"])
            time.sleep(0.05)
            with guard:
                active["now"] -= 1
            return "好"

        with TestClient(create_app(transcribe)) as client:
            threads = [
                threading.Thread(target=lambda: post(client, wav_bytes(tone()), language="zh"))
                for _ in range(4)
            ]
            [t.start() for t in threads]
            [t.join() for t in threads]
        self.assertEqual(active["max"], 1)

    def test_openapi_is_available_for_the_compose_healthcheck(self):
        with TestClient(create_app(lambda s, lang: "")) as client:
            self.assertEqual(client.get("/openapi.json").status_code, 200)


def unexpected(samples, language):
    raise AssertionError("wrong recognizer for this clip")


def routed(transcribe, short, voiced):
    """voiced：固定回報的人聲秒數。"""
    return TestClient(
        create_app(transcribe, transcribe_short=short, voiced=lambda s: voiced),
        raise_server_exceptions=False,
    )


class ShortAudioRoutingTest(unittest.TestCase):
    def test_short_speech_goes_to_the_cpu_recognizer_with_the_language(self):
        seen = {}

        def short(samples, language):
            seen["language"] = language
            return "对"

        with routed(unexpected, short, 0.6) as client:
            response = post(client, wav_bytes(tone()), language="zh")
        self.assertEqual(response.json(), {"text": "對"})
        self.assertEqual(seen["language"], "zh")

    def test_two_seconds_of_speech_or_more_stays_on_the_npu(self):
        with routed(lambda s, lang: "長句", unexpected, 2.0) as client:
            response = post(client, wav_bytes(tone()), language="zh")
        self.assertEqual(response.json(), {"text": "長句"})

    def test_the_route_follows_the_voiced_length_not_the_upload_length(self):
        # 後端送來的音訊帶著 1 秒以上的收尾靜音，短回音的上傳長度常超過 2 秒
        with routed(unexpected, lambda s, lang: "短", 0.6) as client:
            response = post(client, wav_bytes(tone(3.2)), language="zh")
        self.assertEqual(response.json(), {"text": "短"})

    def test_a_short_request_does_not_wait_for_the_npu(self):
        entered, release, done = threading.Event(), threading.Event(), threading.Event()

        def busy_npu(samples, language):
            entered.set()
            release.wait(10)
            return "長"

        lengths = iter([5.0, 0.6])
        app = create_app(
            busy_npu, transcribe_short=lambda s, lang: "短", voiced=lambda s: next(lengths)
        )
        with TestClient(app) as client:
            first = threading.Thread(target=lambda: post(client, wav_bytes(tone()), language="zh"))
            first.start()
            self.assertTrue(entered.wait(5))
            answer = {}

            def short_request():
                answer.update(post(client, wav_bytes(tone()), language="zh").json())
                done.set()

            second = threading.Thread(target=short_request)
            second.start()
            answered_while_npu_busy = done.wait(3)
            release.set()
            first.join(5)
            second.join(5)
        self.assertTrue(answered_while_npu_busy)
        self.assertEqual(answer, {"text": "短"})

    def test_cpu_recognizer_failure_does_not_expose_internal_errors(self):
        def short(samples, language):
            raise RuntimeError("secret model path /opt/x")

        with routed(unexpected, short, 0.6) as client:
            response = post(client, wav_bytes(tone()), language="zh")
        self.assertEqual(response.status_code, 500)
        self.assertNotIn("secret", response.text)

    def test_silero_finds_no_voiced_time_in_noise(self):
        noise = np.random.default_rng(0).normal(0, 0.05, 48000).astype(np.float32)
        self.assertEqual(voiced_seconds(noise), 0.0)


class ShortTranscriberTest(unittest.TestCase):
    def test_low_confidence_segments_are_dropped(self):
        seen = {}

        def segment(text, no_speech_prob, avg_logprob):
            return SimpleNamespace(
                text=text,
                no_speech_prob=no_speech_prob,
                avg_logprob=avg_logprob,
                compression_ratio=1.0,
            )

        class Model:
            def transcribe(self, samples, **options):
                seen.update(options)
                segments = [
                    segment("我同意", 0.05, -0.3),
                    segment("活動的", 0.74, -0.8),  # 多半沒有人聲
                    segment("用紙擦一通", 0.5, -1.3),  # 辨識信心太低
                    segment("但是", 0.1, -0.4),
                ]
                return iter(segments), None

        text = make_short_transcriber(Model())(tone(1.0), "zh")
        self.assertEqual(text, "我同意但是")
        self.assertEqual(seen["language"], "zh")
        self.assertFalse(seen["condition_on_previous_text"])

    def test_repetition_loops_are_dropped_even_when_confident(self):
        # 只跑 temperature=0 之後，重複迴圈不會再被重試，而它的信心分數通常很好看
        def segment(text, compression_ratio):
            return SimpleNamespace(
                text=text,
                no_speech_prob=0.05,
                avg_logprob=-0.2,
                compression_ratio=compression_ratio,
            )

        class Model:
            def transcribe(self, samples, **options):
                return iter([segment("我同意", 2.4), segment("謝謝" * 20, 2.5)]), None

        self.assertEqual(make_short_transcriber(Model())(tone(1.0), "zh"), "我同意")

    def test_low_confidence_audio_is_not_retried_at_higher_temperatures(self):
        # 沒指定 temperature 時 faster-whisper 會依序用六個溫度重試，一段回音要花 3–6 秒
        seen = {}

        class Model:
            def transcribe(self, samples, **options):
                seen.update(options)
                return iter([]), None

        make_short_transcriber(Model())(tone(1.0), "zh")
        self.assertEqual(seen.get("temperature"), 0.0)


class NpuTranscriberTest(unittest.TestCase):
    def test_language_and_task_reach_the_pipeline(self):
        seen = {}

        class Pipeline:
            def get_generation_config(self):
                return SimpleNamespace(task=None, language=None)

            # 和 openvino_genai 一樣：不認得的關鍵字參數會被默默忽略
            def generate(self, samples, generation_config=None, **ignored):
                seen["config"] = generation_config
                return SimpleNamespace(texts=["好"])

        text = make_transcriber(Pipeline())(tone(1.0), "zh")
        self.assertEqual(text, "好")
        self.assertIsNotNone(seen["config"])
        self.assertEqual(seen["config"].language, "<|zh|>")
        self.assertEqual(seen["config"].task, "transcribe")


class ShortModelTest(unittest.TestCase):
    def test_two_workers_with_two_threads_each_so_concurrent_clips_run_in_parallel(self):
        # 預設 1 個 worker：同時進來的短音訊在 CTranslate2 內排隊。2×2 與原本同為 4 條執行緒。
        seen = {}

        class FakeModel:
            def __init__(self, name, **options):
                seen["name"] = name
                seen.update(options)

        model = load_short_model(FakeModel)
        self.assertIsInstance(model, FakeModel)
        self.assertEqual(seen["name"], "small")
        self.assertEqual(seen["device"], "cpu")
        self.assertEqual(seen["compute_type"], "int8")
        self.assertEqual(seen.get("num_workers"), 2)
        self.assertEqual(seen.get("cpu_threads"), 2)


class AudioHelpersTest(unittest.TestCase):
    def test_decode_resamples_to_16khz_mono_float32(self):
        samples = decode_audio(wav_bytes(tone(1.0, rate=24000), rate=24000))
        self.assertEqual(samples.dtype, np.float32)
        self.assertEqual(samples.ndim, 1)
        self.assertAlmostEqual(len(samples), 16000, delta=200)

    def test_silero_vad_drops_noise_that_passes_the_level_gate(self):
        rng = np.random.default_rng(0)
        for name, x in {
            "white noise": rng.normal(0, 0.05, 64000),
            "hum": 0.05 * np.sin(2 * np.pi * 120 * np.arange(64000) / 16000)
            + rng.normal(0, 0.01, 64000),
        }.items():
            self.assertEqual(len(speech_only(x.astype(np.float32))), 0, name)

    def test_is_speech_needs_enough_length_and_level(self):
        self.assertTrue(is_speech(tone(1.0)))
        self.assertFalse(is_speech(tone(0.1)))
        self.assertFalse(is_speech(np.zeros(16000, dtype=np.float32)))


if __name__ == "__main__":
    unittest.main()
