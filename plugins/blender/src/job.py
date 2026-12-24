"""Runs inside Blender, once for each job. runner.rs starts it and reads what it reports.

Arguments after "--": the file with the request, and a folder for results. Reports go out as
lines of JSON on standard input, which is a socket, so that nothing a script prints can be
taken for one. What Blender and scripts print is the log.
"""

import json
import math
import os
import sys
import time
import traceback

import bpy
from mathutils import Euler, Matrix, Vector

REPORTS = os.dup(0)
os.dup2(os.open(os.devnull, os.O_RDONLY), 0)

# The page draws at most this much. More is shown simplified.
MOST_TRIANGLES = 300_000
MOST_INSTANCES = 5_000
MOST_OBJECTS = 5_000
# Moving objects: at most this many moments, and this many seconds to work them out.
MOST_MOMENTS = 120
MOST_PLACES = 15_000
MOMENTS_WITHIN = 10

EEVEE = ("BLENDER_EEVEE", "BLENDER_EEVEE_NEXT")
FORMATS = {"png": ("PNG", "png"), "jpeg": ("JPEG", "jpg"), "exr": ("OPEN_EXR", "exr")}
SHAPES = {
    "cube": lambda: bpy.ops.mesh.primitive_cube_add(size=2),
    "sphere": lambda: bpy.ops.mesh.primitive_uv_sphere_add(),
    "cylinder": lambda: bpy.ops.mesh.primitive_cylinder_add(),
    "cone": lambda: bpy.ops.mesh.primitive_cone_add(),
    "torus": lambda: bpy.ops.mesh.primitive_torus_add(),
    "plane": lambda: bpy.ops.mesh.primitive_plane_add(size=2),
    "point": lambda: bpy.ops.object.light_add(type="POINT"),
    "sun": lambda: bpy.ops.object.light_add(type="SUN"),
    "area": lambda: bpy.ops.object.light_add(type="AREA"),
    "camera": lambda: bpy.ops.object.camera_add(),
}


class Refused(Exception):
    """Something the person can put right. Its words are shown as they are."""


def report(kind, **data):
    line = json.dumps({"report": kind, **data}) + "\n"
    data = line.encode()
    while data:
        data = data[os.write(REPORTS, data) :]


# ---------------------------------------------------------------- the scene, for the page


def rounded(values, digits=5):
    return [round(float(v), digits) if math.isfinite(v) else 0.0 for v in values]


def flat(matrix):
    """Column after column, as WebGL wants it."""
    return rounded((matrix[row][column] for column in range(4) for row in range(4)), 6)


def surface(material):
    """The Principled node of a material, which holds its colour and shine."""
    tree = getattr(material, "node_tree", None)
    if not tree:
        return None
    return next((n for n in tree.nodes if n.type == "BSDF_PRINCIPLED"), None)


def describe_material(material):
    node = surface(material)
    if node is None:
        return {"color": rounded(material.diffuse_color[:3]), "metallic": round(material.metallic, 3), "roughness": round(material.roughness, 3), "glow": 0.0, "fixed": True}
    inputs = node.inputs
    return {
        "color": rounded(inputs["Base Color"].default_value[:3]),
        "metallic": round(inputs["Metallic"].default_value, 3),
        "roughness": round(inputs["Roughness"].default_value, 3),
        "glow": round(inputs["Emission Strength"].default_value, 3),
        # A picture or other nodes decide the colour, so setting it would do nothing
        "fixed": inputs["Base Color"].is_linked,
    }


def rotation_of(thing):
    mode = thing.rotation_mode
    if mode == "XYZ":
        turned = thing.rotation_euler
    elif mode == "QUATERNION":
        turned = thing.rotation_quaternion.to_euler()
    elif mode == "AXIS_ANGLE":
        angle, *axis = thing.rotation_axis_angle
        turned = Matrix.Rotation(angle, 3, Vector(axis)).to_euler()
    else:
        turned = thing.rotation_euler.to_matrix().to_euler()
    return rounded(map(math.degrees, turned), 3)


def set_rotation(thing, degrees):
    turned = Euler([math.radians(v) for v in degrees])
    mode = thing.rotation_mode
    if mode == "XYZ":
        thing.rotation_euler = turned
    elif mode == "QUATERNION":
        thing.rotation_quaternion = turned.to_quaternion()
    elif mode == "AXIS_ANGLE":
        axis, angle = turned.to_quaternion().to_axis_angle()
        thing.rotation_axis_angle = (angle, *axis)
    else:
        thing.rotation_euler = turned.to_matrix().to_euler(mode)


def curves_of(thing):
    """Its animation curves. Blender keeps them in layers since 4.4."""
    data = thing.animation_data
    action = data.action if data else None
    if action is None:
        return []
    if hasattr(action, "layers") and len(action.layers):
        slot = data.action_slot
        bags = [strip.channelbag(slot) for layer in action.layers for strip in layer.strips] if slot else []
        return [curve for bag in bags if bag for curve in bag.fcurves]
    return list(getattr(action, "fcurves", []))


def keys_of(thing):
    return sorted({round(point.co[0]) for curve in curves_of(thing) for point in curve.keyframe_points})[:500]


def describe_object(thing):
    basis = thing.matrix_basis
    try:
        base = thing.matrix_world @ basis.inverted()
    except ValueError:  # A scale of zero
        base = Matrix()
    kind = thing.type.lower()
    about = {
        "name": thing.name,
        "type": kind if kind in ("light", "camera", "empty", "armature") else "mesh",
        "location": rounded(thing.location),
        "rotation": rotation_of(thing),
        "scale": rounded(thing.scale),
        "hidden": bool(thing.hide_render),
        "parent": thing.parent.name if thing.parent else None,
        "world": flat(thing.matrix_world),
        "base": flat(base),
        "keys": keys_of(thing),
        "material": thing.active_material.name if thing.active_material else None,
        # What comes from another file cannot be changed here
        "linked": thing.library is not None or thing.override_library is not None,
    }
    if thing.type == "LIGHT":
        about["light"] = {"kind": thing.data.type.lower(), "power": round(thing.data.energy, 3), "color": rounded(thing.data.color)}
    if thing.type == "CAMERA":
        camera = thing.data
        about["camera"] = {"lens": round(camera.lens, 2), "sensor": round(camera.sensor_width, 2), "flat": camera.type == "ORTHO", "width": round(camera.ortho_scale, 4)}
    return about


def triangles(mesh):
    """Corners, directions and materials of a mesh, one entry for each corner."""
    import numpy

    mesh.calc_loop_triangles()
    count = len(mesh.loop_triangles)
    corners = numpy.empty(count * 3, numpy.int32)
    mesh.loop_triangles.foreach_get("vertices", corners)
    places = numpy.empty(len(mesh.vertices) * 3, numpy.float32)
    mesh.vertices.foreach_get("co", places)
    normals = numpy.empty(count * 9, numpy.float32)
    mesh.loop_triangles.foreach_get("split_normals", normals)
    slots = numpy.empty(count, numpy.int32)
    mesh.loop_triangles.foreach_get("material_index", slots)
    places = numpy.nan_to_num(places.reshape(-1, 3)[corners])
    normals = numpy.nan_to_num(normals.reshape(-1, 3))
    order = numpy.argsort(slots, kind="stable")
    return places.reshape(-1, 3, 3)[order], normals.reshape(-1, 3, 3)[order], slots[order]


def simplify(places, normals, slots, target):
    """Puts corners that are close together in one place, until few enough triangles are left."""
    import numpy

    low = places.min(axis=(0, 1))
    size = max(float((places.max(axis=(0, 1)) - low).max()), 1e-9)
    steps = 512
    while steps >= 4:
        cells = numpy.round((places - low) / size * steps).astype(numpy.int64)
        names = cells[..., 0] * 4_000_003 + cells[..., 1] * 2_003 + cells[..., 2]
        whole = (names[:, 0] != names[:, 1]) & (names[:, 1] != names[:, 2]) & (names[:, 0] != names[:, 2])
        kept = numpy.nonzero(whole)[0]
        _, first = numpy.unique(numpy.sort(names[kept], axis=1), axis=0, return_index=True)
        kept = kept[numpy.sort(first)]
        if len(kept) <= target:
            return (cells[kept] / steps * size + low).astype(numpy.float32), normals[kept], slots[kept]
        steps //= 2
    return places[:target], normals[:target], slots[:target]


def pack(places, normals):
    """Eight bytes for a corner: its place in the box around the mesh, and a direction."""
    import numpy

    places, normals = places.reshape(-1, 3), normals.reshape(-1, 3)
    low, high = places.min(axis=0), places.max(axis=0)
    size = numpy.maximum(high - low, 1e-9)
    out = numpy.zeros((len(places), 8), numpy.uint8)
    out[:, 0:6] = numpy.round((places - low) / size * 65535).astype("<u2").view(numpy.uint8).reshape(-1, 6)
    # A direction folded onto a square, so that two bytes are enough
    total = numpy.maximum(numpy.abs(normals).sum(axis=1), 1e-9)
    x, y, z = (normals[:, i] / total for i in range(3))
    under = z < 0
    folded_x = numpy.where(under, (1 - numpy.abs(y)) * numpy.where(x >= 0, 1, -1), x)
    folded_y = numpy.where(under, (1 - numpy.abs(x)) * numpy.where(y >= 0, 1, -1), y)
    out[:, 6] = numpy.round((folded_x + 1) * 127.5).astype(numpy.uint8)
    out[:, 7] = numpy.round((folded_y + 1) * 127.5).astype(numpy.uint8)
    return out.tobytes(), rounded(low, 6), rounded(size, 6)


def collect(scene):
    """Every mesh once, and where it is shown. Copies share the mesh."""
    graph = bpy.context.evaluated_depsgraph_get()
    meshes, shown, left_out = {}, [], 0
    for one in graph.object_instances:
        thing = one.object
        if thing.type not in {"MESH", "CURVE", "SURFACE", "FONT", "META"}:
            continue
        if len(shown) >= MOST_INSTANCES:
            left_out += 1
            continue
        owner = (one.parent if one.is_instance and one.parent else thing).original
        if owner.hide_render:
            continue
        key = (thing.original.as_pointer(), thing.data.as_pointer() if thing.data else 0)
        if key not in meshes:
            try:
                mesh = thing.to_mesh()
            except RuntimeError:
                mesh = None
            if mesh is None or not len(mesh.polygons):
                meshes[key] = None
            else:
                names = [slot.material.name if slot.material else None for slot in thing.material_slots]
                meshes[key] = (*triangles(mesh), names)
            thing.to_mesh_clear()
        if meshes[key] is not None:
            shown.append((key, owner.name, flat(one.matrix_world)))
    return {key: mesh for key, mesh in meshes.items() if mesh}, shown, left_out


def movements(scene, meshes_of):
    """Where moving things are over time, for the Play button. Only whole objects move."""
    start, end = scene.frame_start, scene.frame_end
    moving = [o for o in scene.objects if o.animation_data or o.parent or o.constraints or o.rigid_body]
    if end <= start or not any(o.animation_data or o.constraints or o.rigid_body for o in moving):
        return None
    moving = moving[:500]
    step = max(1, math.ceil((end - start) / min(MOST_MOMENTS, MOST_PLACES // len(moving))))
    now, until = scene.frame_current, time.monotonic() + MOMENTS_WITHIN
    frames, tracks = [], {o.name: [] for o in moving}
    for frame in range(start, end + 1, step):
        if time.monotonic() > until:
            break
        scene.frame_set(frame)
        frames.append(frame)
        for thing in moving:
            tracks[thing.name].append(flat(thing.matrix_world))
    scene.frame_set(now)
    tracks = {name: places for name, places in tracks.items() if any(p != places[0] for p in places)}
    return {"frames": frames, "tracks": tracks} if tracks else None


def write_scene(folder):
    scene = bpy.context.scene
    bpy.context.view_layer.update()
    meshes, shown, left_out = collect(scene)
    total = sum(len(mesh[0]) for mesh in meshes.values())
    spare, big = MOST_TRIANGLES, sorted(meshes, key=lambda key: len(meshes[key][0]))
    data, list_of, numbers, simple = [], [], {}, False
    at = 0
    # Small meshes first, each with an equal share of what is left
    for i, key in enumerate(big):
        places, normals, slots, names = meshes[key]
        share = max(1, spare // (len(big) - i))
        if len(places) > share:
            places, normals, slots = simplify(places, normals, slots, share)
            simple = True
        if not len(places):
            continue
        spare = max(0, spare - len(places))
        content, low, size = pack(places, normals)
        parts, first = [], 0
        for n in range(1, len(slots) + 1):
            if n == len(slots) or slots[n] != slots[first]:
                name = names[slots[first]] if slots[first] < len(names) else None
                parts.append([first * 3, (n - first) * 3, name])
                first = n
        numbers[key] = len(list_of)
        list_of.append({"from": at, "count": len(places) * 3, "low": low, "size": size, "parts": parts})
        data.append(content)
        at += len(content)
    objects = list(scene.objects)
    render = scene.render
    engine = render.engine
    eevee = engine in EEVEE
    about = {
        "objects": [describe_object(o) for o in objects[:MOST_OBJECTS]],
        "count": len(objects),
        "materials": {m.name: describe_material(m) for m in bpy.data.materials if m.users},
        "meshes": list_of,
        "shown": [[numbers[key], name, place] for key, name, place in shown if key in numbers],
        "triangles": total,
        "simplified": simple,
        "left_out": left_out,
        "camera": scene.camera.name if scene.camera else None,
        "world": rounded(scene.world.color) if scene.world else [0.05, 0.05, 0.05],
        "frames": {"start": scene.frame_start, "end": scene.frame_end, "now": scene.frame_current, "rate": round(render.fps / render.fps_base, 3)},
        "render": {
            "engine": "eevee" if eevee else "cycles" if engine == "CYCLES" else engine.lower(),
            "size": [render.resolution_x, render.resolution_y],
            "scale": render.resolution_percentage,
            "samples": scene.eevee.taa_render_samples if eevee else scene.cycles.samples if hasattr(scene, "cycles") else 1,
            "denoise": bool(getattr(getattr(scene, "cycles", None), "use_denoising", False)),
        },
        "missing": missing_files(),
        "movement": movements(scene, numbers),
    }
    with open(os.path.join(folder, "scene.bin"), "wb") as out:
        out.writelines(data)
    with open(os.path.join(folder, "scene.json"), "w", encoding="utf-8") as out:
        json.dump(about, out, separators=(",", ":"))


def missing_files():
    """Pictures and libraries that the project uses and that are not in the projects folder."""
    paths = [i.filepath for i in bpy.data.images if i.source in {"FILE", "SEQUENCE", "MOVIE"} and not i.packed_file and i.filepath and i.users]
    paths += [library.filepath for library in bpy.data.libraries]
    return sorted({p for p in paths if "<UDIM>" not in p and not os.path.exists(bpy.path.abspath(p))})[:20]


# ---------------------------------------------------------------- changes


def find(name):
    thing = bpy.context.scene.objects.get(name)
    if thing is None:
        raise Refused(f"There is no object named {name}.")
    if thing.library is not None:
        raise Refused(f"{name} comes from another file and cannot be changed here.")
    return thing


def material_of(thing):
    """The material to change. An object without one gets one."""
    if not hasattr(thing.data, "materials"):
        raise Refused(f"{thing.name} cannot have a material.")
    if thing.active_material is None:
        material = bpy.data.materials.new(thing.name)
        if hasattr(material, "use_nodes") and not material.node_tree:
            material.use_nodes = True
        if len(thing.material_slots):
            thing.active_material = material
        else:
            thing.data.materials.append(material)
    return thing.active_material


def set_shine(thing, change):
    material = material_of(thing)
    node = surface(material)
    if node is None:
        raise Refused(f"The material {material.name} is made of other nodes. Change it with a script.")
    if "color" in change:
        if node.inputs["Base Color"].is_linked:
            raise Refused(f"The colour of {material.name} comes from other nodes. Change it with a script.")
        node.inputs["Base Color"].default_value = (*change["color"], 1)
        material.diffuse_color = (*change["color"], 1)
    for name, socket in (("metallic", "Metallic"), ("roughness", "Roughness"), ("glow", "Emission Strength")):
        if name in change:
            node.inputs[socket].default_value = change[name]
    if change.get("glow") and "Emission Color" in node.inputs and not node.inputs["Emission Color"].is_linked:
        # It glows in its own colour, and not in white
        node.inputs["Emission Color"].default_value = node.inputs["Base Color"].default_value


def set_object(change):
    thing = find(change["object"])
    if "location" in change:
        thing.location = change["location"]
    if "rotation" in change:
        set_rotation(thing, change["rotation"])
    if "scale" in change:
        thing.scale = change["scale"]
    if "hidden" in change:
        thing.hide_render = thing.hide_viewport = change["hidden"]
    if "power" in change or (thing.type == "LIGHT" and "color" in change):
        if thing.type != "LIGHT":
            raise Refused(f"{thing.name} is not a light.")
        if "power" in change:
            thing.data.energy = change["power"]
        if "color" in change:
            thing.data.color = change["color"]
    elif any(name in change for name in ("color", "metallic", "roughness", "glow")):
        set_shine(thing, change)
    if "lens" in change:
        if thing.type != "CAMERA":
            raise Refused(f"{thing.name} is not a camera.")
        thing.data.lens = change["lens"]
    if "material" in change:
        material = bpy.data.materials.get(change["material"] or "")
        if change["material"] and material is None:
            raise Refused(f"There is no material named {change['material']}.")
        if not hasattr(thing.data, "materials"):
            raise Refused(f"{thing.name} cannot have a material.")
        thing.active_material = material
    if "rename" in change:
        if change["rename"] in bpy.data.objects and bpy.data.objects[change["rename"]] != thing:
            raise Refused(f"There already is an object named {change['rename']}.")
        thing.name = change["rename"]
    return thing


def add_object(change):
    # A person may have left the file in edit mode
    if bpy.context.object and bpy.context.object.mode != "OBJECT":
        bpy.ops.object.mode_set(mode="OBJECT")
    SHAPES[change["shape"]]()
    thing = bpy.context.object
    if change.get("name"):
        if change["name"] in bpy.data.objects:
            raise Refused(f"There already is an object named {change['name']}.")
        thing.name = change["name"]
    thing.location = change.get("location", (0, 0, 0))
    if thing.type == "CAMERA" and bpy.context.scene.camera is None:
        bpy.context.scene.camera = thing
    if thing.type == "LIGHT" and thing.data.type != "SUN":
        thing.data.energy = 500
    return thing


def duplicate(change):
    thing = find(change["object"])
    copy = thing.copy()
    if copy.data:
        copy.data = thing.data.copy()
    if copy.animation_data and copy.animation_data.action:
        copy.animation_data.action = copy.animation_data.action.copy()
    for collection in thing.users_collection:
        collection.objects.link(copy)
    copy.location.x += 1
    return copy


def key_object(change):
    thing = find(change["object"])
    turned = {"QUATERNION": "rotation_quaternion", "AXIS_ANGLE": "rotation_axis_angle"}
    for path in ("location", turned.get(thing.rotation_mode, "rotation_euler"), "scale"):
        thing.keyframe_insert(path, frame=change["frame"])
    return thing


def clear_keys(change):
    thing = find(change["object"])
    thing.animation_data_clear()
    return thing


def set_frames(change):
    scene = bpy.context.scene
    if "start" in change or "end" in change:
        scene.frame_start = change.get("start", scene.frame_start)
        scene.frame_end = change.get("end", scene.frame_end)
        if scene.frame_end < scene.frame_start:
            raise Refused("The last frame comes before the first one.")
    if "now" in change:
        scene.frame_set(change["now"])


def set_camera(change):
    thing = find(change["object"])
    if thing.type != "CAMERA":
        raise Refused(f"{thing.name} is not a camera.")
    bpy.context.scene.camera = thing


def delete(change):
    bpy.data.objects.remove(find(change["object"]), do_unlink=True)


CHANGES = {"set": set_object, "add": add_object, "delete": delete, "duplicate": duplicate, "key": key_object, "clear-keys": clear_keys, "frames": set_frames, "use-camera": set_camera}


def edit(request):
    names = []
    for change in request["changes"]:
        thing = CHANGES[change["change"]](change)
        if thing is not None:
            names.append(thing.name)
    return {"names": names}


def looks():
    """Enough about each object to tell whether a script changed it."""
    seen = {}
    for thing in bpy.context.scene.objects:
        data = thing.data
        points = len(data.vertices) if thing.type == "MESH" else 0
        seen[thing.name] = (flat(thing.matrix_world), thing.hide_render, points, data.name if data else "", [s.material.name if s.material else "" for s in thing.material_slots])
    return seen


def run_script(request):
    bpy.context.view_layer.update()
    before = looks()
    try:
        exec(compile(request["script"], "script.py", "exec"), {"__name__": "__main__", "bpy": bpy})
    except SystemExit as end:
        if end.code not in (None, 0):
            raise Refused(f"The script ended with {end.code}.") from None
    except BaseException as error:
        frames = [f for f in traceback.extract_tb(error.__traceback__) if f.filename == "script.py"]
        line = frames[-1].lineno if frames else getattr(error, "lineno", None)
        # Only the part of the script is of use, not how it was started
        shown = traceback.TracebackException.from_exception(error)
        shown.stack = traceback.StackSummary.from_list([f for f in shown.stack if f.filename != __file__])
        print("".join(shown.format()), file=sys.stderr, flush=True)
        report("failed", error=f"{type(error).__name__}: {error}"[:500], line=line)
        sys.stdout.flush()
        os._exit(1)
    bpy.context.view_layer.update()
    after = looks()
    return {
        "added": len(after.keys() - before.keys()),
        "removed": len(before.keys() - after.keys()),
        "changed": sum(1 for name in after.keys() & before.keys() if after[name] != before[name]),
    }


# ---------------------------------------------------------------- pictures


def use_device(scene, device):
    """The processor, or one kind of graphics card, such as OPTIX."""
    if device == "cpu":
        scene.cycles.device = "CPU"
        return
    preferences = bpy.context.preferences.addons["cycles"].preferences
    preferences.compute_device_type = device
    found = preferences.get_devices_for_type(device)
    for one in found:
        one.use = one.type != "CPU"
    if not any(one.use for one in found):
        raise Refused(f"There is no graphics card for {device}.")
    scene.cycles.device = "GPU"


def prepare(scene, options):
    render = scene.render
    engine = options.get("engine")
    if engine == "cycles":
        render.engine = "CYCLES"
    elif engine == "eevee":
        known = [e.identifier for e in type(render).bl_rna.properties["engine"].enum_items]
        # EEVEE had another name between 4.2 and 4.5, and the list only has what is built in
        for name in reversed(EEVEE):
            if name in known or name == EEVEE[0]:
                try:
                    render.engine = name
                    break
                except TypeError:
                    continue
    if "size" in options:
        render.resolution_x, render.resolution_y = options["size"]
    if "scale" in options:
        render.resolution_percentage = options["scale"]
    if render.engine == "CYCLES":
        use_device(scene, options.get("device", "cpu"))
        if "samples" in options:
            scene.cycles.samples = options["samples"]
        if "denoise" in options:
            scene.cycles.use_denoising = options["denoise"]
        return scene.cycles.samples
    if render.engine in EEVEE:
        if "samples" in options:
            scene.eevee.taa_render_samples = options["samples"]
        return scene.eevee.taa_render_samples
    return 1


def check_engine(scene, eevee_works):
    """Everything except Cycles draws with the graphics system, which a server may not have."""
    if scene.render.engine == "CYCLES" or eevee_works:
        return
    name = "EEVEE" if scene.render.engine in EEVEE else scene.render.engine.title()
    raise Refused(f"This project renders with {name}, which does not work on this server. Choose Cycles.")


def set_format(settings, name):
    if hasattr(settings, "media_type"):
        settings.media_type = "IMAGE"
    settings.file_format = FORMATS[name][0]


def render(request):
    scene = bpy.context.scene
    if scene.camera is None:
        raise Refused("The scene has no camera to render from.")
    options = request["options"]
    samples = prepare(scene, options)
    check_engine(scene, request.get("eevee", True))
    kind, folder = options["format"], request["to"]
    first = request["frames"][0] if request.get("frames") else scene.frame_current
    last = request["frames"][1] if request.get("frames") else first
    settings = scene.render.image_settings
    scene.render.use_file_extension = False
    scene.render.use_overwrite = True
    now = {"frame": first, "last": -1.0}

    def progress(*words):
        text = str(words[0]) if words else ""
        part = next((p for p in text.split("|") if "ample" in p and "/" in p), None)
        if part is None or time.monotonic() - now["last"] < 0.3:
            return
        digits = part.replace("Rendering", "").replace("Samples", "").replace("samples", "").replace("Sample", "").split("/")
        try:
            done, of = int(digits[0]), int(digits[1])
        except ValueError:
            return
        now["last"] = time.monotonic()
        report("progress", frame=now["frame"], sample=done, samples=of)

    bpy.app.handlers.render_stats.append(progress)
    report("begin", first=first, last=last, samples=samples, engine=scene.render.engine.lower())
    os.makedirs(folder, exist_ok=True)
    os.makedirs(os.path.join(folder, ".small"), exist_ok=True)
    for frame in range(first, last + 1):
        now["frame"] = frame
        began = time.monotonic()
        report("progress", frame=frame, sample=0, samples=samples)
        scene.frame_set(frame)
        name = f"{frame:04d}.{FORMATS[kind][1]}"
        set_format(settings, kind)
        scene.render.filepath = os.path.join(folder, name)
        bpy.ops.render.render(write_still=True)
        if not os.path.exists(scene.render.filepath):
            raise Refused(f"Blender did not write a picture for frame {frame}.")
        # A copy that every browser can show
        set_format(settings, "jpeg")
        settings.color_mode, settings.quality = "RGB", 85
        small = os.path.join(folder, ".small", f"{frame:04d}.jpg")
        bpy.data.images["Render Result"].save_render(small, scene=scene)
        set_format(settings, kind)
        report("frame", frame=frame, file=name, seconds=round(time.monotonic() - began, 1))
    return {}


def try_out(request):
    """Finds out what works here by rendering something tiny."""
    scene = bpy.context.scene
    scene.render.resolution_x = scene.render.resolution_y = 32
    scene.render.resolution_percentage = 100
    scene.render.filepath = "/tmp/try.png"
    scene.render.use_file_extension = False
    if request["what"] == "eevee":
        prepare(scene, {"engine": "eevee", "samples": 1})
        report("trying", what="eevee")
        bpy.ops.render.render(write_still=True)
        try:
            import gpu

            name = gpu.platform.renderer_get()
        except (ImportError, SystemError):
            name = ""
        report("works", what="eevee", name=name)
        return {}
    report("version", version=bpy.app.version_string)
    preferences = bpy.context.preferences.addons["cycles"].preferences
    kinds = [kind[0] for kind in preferences.get_device_types(bpy.context) if kind[0] != "NONE"]
    # The fastest one for a card comes first
    kinds.sort(key=lambda kind: ["OPTIX", "HIP", "ONEAPI", "CUDA"].index(kind) if kind in ("OPTIX", "HIP", "ONEAPI", "CUDA") else 9)
    for kind in ["cpu", *kinds]:
        if kind in request.get("skip", []):
            continue
        names = [d.name for d in preferences.get_devices_for_type(kind) if d.type != "CPU"] if kind != "cpu" else ["Processor"]
        if not names:
            continue
        report("trying", what=kind)
        try:
            prepare(scene, {"engine": "cycles", "samples": 1, "device": kind})
            bpy.ops.render.render(write_still=True)
            report("works", what=kind, name=", ".join(sorted(set(names))))
        except (RuntimeError, Refused) as error:
            print(f"{kind}: {error}", file=sys.stderr)
    return {}


# ---------------------------------------------------------------- one job


def main():
    request_file, results = sys.argv[sys.argv.index("--") + 1 :][:2]
    with open(request_file, encoding="utf-8") as file:
        request = json.load(file)
    kind = request["job"]
    bpy.context.preferences.filepaths.save_version = 0
    done = {"render": render, "script": run_script, "edit": edit, "try": try_out}.get(kind, lambda _: {})(request)
    if kind in ("script", "edit", "new"):
        target = request["file"]
        bpy.ops.wm.save_as_mainfile(filepath=target, compress=request.get("compress", False), relative_remap=False)
    if kind in ("script", "edit", "new", "open"):
        write_scene(results)
    report("done", **done)


try:
    main()
except Refused as error:
    report("failed", error=str(error))
    sys.stdout.flush()
    os._exit(1)
except Exception as error:
    traceback.print_exc()
    # Blender puts "Error: " in front of its own words
    words = str(error).strip().removeprefix("Error: ")
    report("failed", error=(words or type(error).__name__)[:500])
    sys.stdout.flush()
    os._exit(1)
