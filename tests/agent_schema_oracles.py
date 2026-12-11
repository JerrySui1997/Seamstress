"""Pure discovery-oracle regressions; never starts an editor or GPU process.

Run: python tests/agent_schema_oracles.py
Fixtures are deliberately minimal independent contract examples, not generated
from the implementation or extracted from its source.
"""
import copy
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "python"))
from agent_brush_frames import assert_metric_schema


def obj(**properties):
    return dict(type="object", additionalProperties=False,
                required=list(properties), properties=properties)


def fixture():
    units = ("object", "viewport", "texture")
    modes = ("tangent_plane", "fixed_plane", "camera_plane")
    radii = {
        "object": dict(type="number", exclusiveMinimum=0, **{"x-unit": "metres"}),
        "viewport": dict(type="number", minimum=.01, maximum=8192,
                         **{"x-unit": "logical_viewport_pixels"}),
        "texture": dict(type="number", minimum=.01, maximum=8192,
                        **{"x-unit": "reference_texels"}),
    }
    def brush(unit):
        return obj(radius=copy.deepcopy(radii[unit]))
    view = obj(camera={}, viewport={})
    def geometry(unit, mode):
        alignment = obj(type=dict(const=mode))
        if mode == "fixed_plane":
            alignment["properties"]["frame"] = obj(tangent={}, bitangent={}, normal={})
            alignment["required"].append("frame")
        return dict(alignment=alignment, sizing=obj(units=dict(const=unit)), reach={})
    def stroke(path, unit="texture", version=None):
        return obj(brush=brush(unit), path=path,
                   evaluator_version=version or dict(const=2))
    old_paths = [obj(space=dict(const=t), points={})
                 for t in ("uv_polygon", "uv", "surface", "surface_brush")]
    for path in old_paths[2:]:
        path["properties"]["radius_world"] = dict(exclusiveMinimum=0)
        path["required"].append("radius_world")
    strokes = [stroke(dict(oneOf=old_paths), version=dict(enum=[1, 2]))]
    for unit in units:
        paths = []
        for mode in modes:
            path = obj(space=dict(const="surface_brush_frame"), **geometry(unit, mode))
            if unit == "viewport" or mode == "camera_plane":
                path["properties"]["view"] = copy.deepcopy(view)
                path["required"].append("view")
            paths.append(path)
        strokes.append(stroke(dict(oneOf=paths), unit))
    filter_settings = obj(algorithm=dict(const="lazy_mouse_v1"),
                          distance=dict(minimum=.25, maximum=512),
                          finish=dict(enum=["stop", "cursor"]))
    strokes.append(stroke(obj(space=dict(const="uv_stabilized"),
                              settings=filter_settings, input={}, dabs={})))
    footprints = [("texture", obj(type=dict(const="legacy"),
                   radius_world=dict(exclusiveMinimum=0), reach={}))]
    footprints += [(u, obj(type=dict(const="explicit"), **geometry(u, m)))
                   for u in units for m in modes]
    for unit, footprint in footprints:
        strokes.append(stroke(obj(space=dict(const="surface_stabilized"),
            view=copy.deepcopy(view), footprint=footprint, settings=filter_settings,
            input={}, dabs={}, spacing_pixels={}), unit))
    portable = [obj(brush=brush("texture"), surface_reach={})]
    for unit in units:
        portable.append(obj(brush=brush(unit), surface_reach={},
            alignment=obj(type=dict(enum=list(modes))), sizing=obj(units=dict(const=unit))))
    enabled = obj(algorithm=dict(const="lazy_mouse_v1"),
        uv_distance=dict(minimum=.25, maximum=512),
        screen_distance=dict(minimum=.25, maximum=512), finish=dict(enum=["stop", "cursor"]))
    for original in list(portable):
        branch = copy.deepcopy(original)
        branch["properties"]["stabilization"] = copy.deepcopy(enabled)
        branch["required"].append("stabilization")
        portable.append(branch)
    draft = "https://json-schema.org/draft/2020-12/schema"
    return {
        "paint.stroke": dict(obj(stroke={"$ref": "#/$defs/stroke"}),
            **{"$schema": draft, "$defs": {"stroke": dict(oneOf=strokes)}}),
        "paint.preset.save": dict(obj(settings=dict(oneOf=portable)), **{"$schema": draft}),
    }


class Host:
    def __init__(self, schemas):
        self.schemas = schemas

    def call(self, method, *, command):
        assert method == "capabilities.schema"
        return dict(input_schema=self.schemas[command])


class DiscoveryOracleTests(unittest.TestCase):
    def check(self, schemas):
        return assert_metric_schema(Host(schemas))

    def test_new_contract_passes(self):
        self.assertEqual(self.check(fixture()), dict(object="metres",
            viewport="logical_viewport_pixels", texture="reference_texels"))

    def test_mutations_reject(self):
        def strokes(s): return s["paint.stroke"]["$defs"]["stroke"]["oneOf"]
        def portable(s): return s["paint.preset.save"]["properties"]["settings"]["oneOf"]
        def path(s, i): return strokes(s)[i]["properties"]["path"]
        mutations = {
            "missing_branch": lambda s: strokes(s).pop(),
            "duplicate_branch": lambda s: strokes(s).__setitem__(14, copy.deepcopy(strokes(s)[13])),
            "old_tag": lambda s: path(s, 0)["oneOf"][0]["properties"]["space"].update(const="uv"),
            "duplicate_mode": lambda s: path(s, 1)["oneOf"][1]["properties"]["alignment"]["properties"]["type"].update(const="tangent_plane"),
            "inconsistent_unit": lambda s: path(s, 2)["oneOf"][1]["properties"]["sizing"]["properties"]["units"].update(const="texture"),
            "missing_old_view": lambda s: path(s, 2)["oneOf"][0]["required"].remove("view"),
            "missing_resolved_view": lambda s: path(s, 5)["required"].remove("view"),
            "forbidden_old_view": lambda s: path(s, 1)["oneOf"][0]["properties"].update(view={}),
            "forbidden_uv_view": lambda s: path(s, 4)["properties"].update(view={}),
            "resolved_units": lambda s: path(s, 7)["properties"]["footprint"]["properties"]["sizing"]["properties"]["units"].update(const="texture"),
            "radius_unit": lambda s: strokes(s)[5]["properties"]["brush"]["properties"]["radius"].update({"x-unit": "metres"}),
            "radius_bound": lambda s: strokes(s)[6]["properties"]["brush"]["properties"]["radius"].update(exclusiveMinimum=-1),
            "wrong_tag": lambda s: path(s, 4)["properties"]["space"].update(const="uv"),
            "missing_fixed_frame": lambda s: path(s, 7)["properties"]["footprint"]["properties"]["alignment"]["required"].remove("frame"),
            "missing_portable": lambda s: portable(s).pop(),
            "duplicate_portable": lambda s: portable(s).__setitem__(7, copy.deepcopy(portable(s)[6])),
            "enabled_optional": lambda s: portable(s)[4]["required"].remove("stabilization"),
            "enabled_algorithm": lambda s: portable(s)[4]["properties"]["stabilization"]["properties"]["algorithm"].update(const="off"),
            "enabled_distance": lambda s: portable(s)[6]["properties"]["stabilization"]["properties"]["uv_distance"].update(minimum=0),
            "enabled_finish": lambda s: portable(s)[5]["properties"]["stabilization"]["properties"]["finish"].update(enum=["stop"]),
            "enabled_unknown_field": lambda s: portable(s)[7]["properties"]["stabilization"]["properties"].update(enabled={}),
            "captured_portable_view": lambda s: portable(s)[0]["properties"].update(view={}),
            "dangling_ref": lambda s: s["paint.stroke"]["properties"]["stroke"].update({"$ref": "#/$defs/missing"}),
            "external_ref": lambda s: s["paint.stroke"]["properties"]["stroke"].update({"$ref": "other.json"}),
            "unreachable_def": lambda s: s["paint.stroke"]["$defs"].update(unused={}),
            "wrong_draft": lambda s: s["paint.preset.save"].update({"$schema": "old"}),
        }
        for name, mutate in mutations.items():
            with self.subTest(name=name):
                schemas = fixture()
                mutate(schemas)
                with self.assertRaises(AssertionError):
                    self.check(schemas)

    def test_branch_order_is_not_semantics(self):
        schemas = fixture()
        schemas["paint.stroke"]["$defs"]["stroke"]["oneOf"].reverse()
        schemas["paint.preset.save"]["properties"]["settings"]["oneOf"].reverse()
        self.check(schemas)

    def test_reachable_nested_local_refs(self):
        schemas = fixture()
        schema = schemas["paint.stroke"]
        branches = schema["$defs"]["stroke"]["oneOf"]
        schema["$defs"]["radius"] = branches[1]["properties"]["brush"]["properties"]["radius"]
        branches[1]["properties"]["brush"]["properties"]["radius"] = {"$ref": "#/$defs/radius"}
        self.check(schemas)
        schema["$defs"]["radius"] = {"$ref": "#/$defs/missing"}
        with self.assertRaises(AssertionError):
            self.check(schemas)


if __name__ == "__main__":
    unittest.main(verbosity=2)
