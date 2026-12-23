// Copies pixels to the same place between a picture with several samples per pixel and a plain one.

float4 corners(uint i : SV_VertexID) : SV_Position {
    return float4(i == 1 ? 3 : -1, i == 2 ? -3 : 1, 0, 1);
}

Texture2D<float4> plain_picture : register(t0);

float4 plain(float4 at : SV_Position) : SV_Target {
    return plain_picture.Load(int3(at.xy, 0));
}

Texture2DMS<float4> sampled_picture : register(t0);

float4 samples(float4 at : SV_Position) : SV_Target {
    uint w, h, n;
    sampled_picture.GetDimensions(w, h, n);
    float4 sum = 0;
    for (uint i = 0; i < n; i++)
        sum += sampled_picture.Load(int2(at.xy), i);
    return sum / n;
}
