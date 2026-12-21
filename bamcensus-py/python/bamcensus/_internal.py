from __future__ import annotations

from collections.abc import Iterable, Mapping
import json
import os
from typing import TYPE_CHECKING, Any

if TYPE_CHECKING:
    import geopandas as gpd
    import pandas as pd

try:
    from . import bamcensus_py as api
except ImportError:  # pragma: no cover - allows unit testing pure-Python helpers before building extension
    try:
        import bamcensus_py as api
    except ImportError:
        api = None


def _require_pandas() -> Any:
    """Import ``pandas`` lazily or raise a clear ``ImportError``."""
    try:
        import pandas as pd
    except ImportError as exc:
        raise ImportError(
            "pandas is required for DataFrame output; install it with 'pip install pandas' "
            "or 'pip install bamcensus[geo]'"
        ) from exc
    return pd


def _require_geo() -> tuple[Any, Any, Any, Any]:
    """Import ``geopandas``, ``pandas``, and ``shapely`` lazily or raise a clear ``ImportError``."""
    try:
        import geopandas as gpd
        import pandas as pd
        import shapely
        from shapely import wkt
    except ImportError as exc:
        raise ImportError(
            "geopandas, pandas, and shapely are required for GeoDataFrame output; "
            "install them with 'pip install bamcensus[geo]'"
        ) from exc
    return gpd, pd, shapely, wkt


def _normalize_polygon(polygon: Any) -> str:
    """Normalize a polygon input (WKT, GeoJSON, path, Shapely, GeoDataFrame/GeoSeries) to WKT, GeoJSON, or path string."""
    if isinstance(polygon, (str, os.PathLike)):
        return os.fspath(polygon)

    try:
        import geopandas as gpd
        import shapely
    except ImportError:
        gpd = None
        shapely = None

    if gpd is not None and shapely is not None and isinstance(polygon, (gpd.GeoDataFrame, gpd.GeoSeries)):
        series = polygon.geometry if isinstance(polygon, gpd.GeoDataFrame) else polygon
        series = series.dropna()
        if series.empty:
            raise ValueError("polygon GeoDataFrame/GeoSeries must not be empty")
        if series.crs is not None:
            epsg = series.crs.to_epsg()
            if epsg not in (4326, 4269):
                series = series.to_crs("EPSG:4326")
        merged = shapely.unary_union(series.to_numpy())
        if merged.is_empty:
            raise ValueError("polygon geometry must not be empty")
        return merged.wkt

    if shapely is not None:
        from shapely.geometry.base import BaseGeometry

        if isinstance(polygon, BaseGeometry):
            if polygon.is_empty:
                raise ValueError("polygon geometry must not be empty")
            return polygon.wkt

    if isinstance(polygon, Mapping) or hasattr(polygon, "__geo_interface__"):
        geo = polygon if isinstance(polygon, Mapping) else polygon.__geo_interface__
        if shapely is not None:
            from shapely.geometry import shape

            if isinstance(geo, Mapping) and geo.get("type") == "FeatureCollection":
                features = geo.get("features") or []
                geoms = [
                    shape(feat["geometry"])
                    for feat in features
                    if isinstance(feat, Mapping) and feat.get("geometry") is not None
                ]
                if not geoms:
                    raise ValueError("FeatureCollection must contain at least one geometry")
                merged = shapely.unary_union(geoms)
            elif isinstance(geo, Mapping) and geo.get("type") == "Feature":
                if geo.get("geometry") is None:
                    raise ValueError("GeoJSON Feature has no geometry")
                merged = shape(geo["geometry"])
            else:
                merged = shape(geo)
            if merged.is_empty:
                raise ValueError("polygon geometry must not be empty")
            return merged.wkt
        return json.dumps(dict(geo) if isinstance(geo, Mapping) else geo)

    raise TypeError(
        f"Unsupported polygon type {type(polygon).__name__}; expected WKT/GeoJSON/path string, "
        "Shapely geometry, GeoDataFrame/GeoSeries, or GeoJSON mapping"
    )


def _normalize_kwargs(kwds: dict[str, Any]) -> dict[str, Any]:
    """Strip ``None`` values, normalize GEOID/segment iterables, and convert polygon inputs."""
    out = {k: v for k, v in kwds.items() if v is not None}

    if "geoids" in out:
        geoids = out["geoids"]
        if isinstance(geoids, str):
            normalized_geoids = geoids.strip()
        elif isinstance(geoids, Iterable):
            normalized_geoids = ",".join(
                str(item).strip() for item in geoids if item is not None and str(item).strip()
            )
        else:
            normalized_geoids = str(geoids).strip()

        if normalized_geoids:
            out["geoids"] = normalized_geoids
        else:
            out.pop("geoids", None)

    if "polygon" in out:
        out["polygon"] = _normalize_polygon(out["polygon"])

    if "geoids" in out and "polygon" in out:
        raise ValueError("Cannot specify both 'geoids' and 'polygon'")

    for list_key in ("acs_query", "variables", "wac_segments", "rac_segments", "od_segments"):
        if list_key in out and not isinstance(out[list_key], str):
            if isinstance(out[list_key], Iterable):
                normalized_list = ",".join(
                    str(item).strip()
                    for item in out[list_key]
                    if item is not None and str(item).strip()
                )
                if normalized_list:
                    out[list_key] = normalized_list
                else:
                    out.pop(list_key, None)

    return out


def _require_api() -> Any:
    """Return the compiled ``bamcensus_py`` native extension or raise ``RuntimeError``."""
    if api is None:
        raise RuntimeError("bamcensus_py native extension is not built or installed")
    return api


def _records_to_geodataframe(data: list[dict[str, Any]]) -> gpd.GeoDataFrame:
    """Convert native record dicts with a WKT ``geometry`` field into an EPSG:4326 ``GeoDataFrame``."""
    gpd, pd, _shapely, wkt = _require_geo()
    df = pd.DataFrame.from_records(data)
    if df.empty:
        return gpd.GeoDataFrame(
            pd.DataFrame({"geometry": pd.Series(dtype="object")}),
            geometry="geometry",
            crs="EPSG:4326",
        )
    df["geometry"] = df.geometry.apply(wkt.loads)
    return gpd.GeoDataFrame(df, geometry="geometry", crs="EPSG:4326")
